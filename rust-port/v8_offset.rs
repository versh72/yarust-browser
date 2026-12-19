//! UTC branch of DateCache::LocalOffsetInMs in 26.11.2.1267, RVA 0x571fbf0.
//! The caller owns the time-zone rules. Use a fresh cache when they change.
use super::{time_clip, DateCache, Fields, MS_PER_DAY};
use std::io;

const PROBE: i64 = 19 * MS_PER_DAY;
const COUNT: usize = 32;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Interval {
    start: i64,
    end: i64,
    offset: i32,
    used: i32,
}

const EMPTY: Interval = Interval {
    start: 0,
    end: -1,
    offset: 0,
    used: 0,
};

/// Corresponds to DateCache + 8. The two native pointers are indices here.
#[repr(C)]
struct Offsets {
    slots: [Interval; COUNT],
    clock: i32,
    before: usize,
    after: usize,
}

impl Default for Offsets {
    fn default() -> Self {
        Self {
            slots: [EMPTY; COUNT],
            clock: 0,
            before: 0,
            after: 1,
        }
    }
}

impl Offsets {
    fn touch(&mut self, i: usize) {
        self.clock += 1;
        self.slots[i].used = self.clock;
    }

    fn evict(&mut self, keep: Option<usize>) -> usize {
        let i = (0..COUNT)
            .filter(|&j| Some(j) != keep)
            .min_by_key(|&j| self.slots[j].used)
            .unwrap();
        self.slots[i] = EMPTY;
        i
    }

    // 0x571fe9d. Find the closest ranges bracketing the new timestamp.
    fn probe(&mut self, t: i64) {
        let mut left: Option<usize> = None;
        let mut right: Option<usize> = None;
        for (i, s) in self.slots.iter().enumerate() {
            if s.start > s.end {
                continue;
            }
            if s.start <= t {
                if left.is_none_or(|j| s.start > self.slots[j].start) {
                    left = Some(i);
                }
            } else if right.is_none_or(|j| s.end < self.slots[j].end) {
                right = Some(i);
            }
        }
        let empty = |s: Interval| s.start > s.end;
        self.before = left.unwrap_or_else(|| {
            if empty(self.slots[self.before]) {
                self.before
            } else {
                self.evict(right)
            }
        });
        self.after = right.unwrap_or_else(|| {
            if self.before != self.after && empty(self.slots[self.after]) {
                self.after
            } else {
                self.evict(Some(self.before))
            }
        });
    }

    fn extend_or_replace(&mut self, t: i64, offset: i32) {
        let s = self.slots[self.after];
        if s.start <= s.end {
            if t <= s.end && t >= s.start - PROBE && offset == s.offset {
                self.slots[self.after].start = t;
                return;
            }
            self.after = self.evict(Some(self.before));
        }
        self.slots[self.after] = Interval {
            start: t,
            end: t,
            offset,
            used: 0,
        };
        self.touch(self.after);
    }

    fn swap(&mut self) {
        std::mem::swap(&mut self.before, &mut self.after);
    }

    fn resolve(
        &mut self,
        t: i64,
        lookup: &mut impl FnMut(i64) -> io::Result<i32>,
    ) -> io::Result<i32> {
        if self.clock >= 0x7fff_fff5 {
            *self = Self::default();
        }
        let current = self.slots[self.before];
        if !(current.start..=current.end).contains(&t) {
            self.probe(t);
        }
        let i = self.before;
        let left = self.slots[i];
        if left.start > left.end {
            let offset = lookup(t)?;
            self.slots[i] = Interval {
                start: t,
                end: t,
                offset,
                used: 0,
            };
            self.touch(i);
            return Ok(offset);
        }
        let limit = left.end + PROBE;
        if t > limit {
            let offset = lookup(t)?;
            self.extend_or_replace(t, offset);
            self.swap();
            return Ok(offset);
        }
        self.touch(i);
        if t <= left.end {
            return Ok(left.offset);
        }

        let right = self.slots[self.after];
        if right.start > right.end || right.start >= limit {
            self.extend_or_replace(limit, lookup(limit)?);
        } else {
            self.touch(self.after);
        }
        let j = self.after;
        if left.offset == self.slots[j].offset {
            self.slots[i].end = self.slots[j].end;
            self.slots[j] = EMPTY;
            return Ok(left.offset);
        }

        // 0x572031d..0x572054d. Four bisections, then the requested instant.
        for _ in 0..4 {
            let end = self.slots[i].end;
            let mid = end + (self.slots[j].start - end) / 2;
            let offset = lookup(mid)?;
            if offset == left.offset {
                self.slots[i].end = mid;
                if t <= mid {
                    return Ok(offset);
                }
            } else {
                self.slots[j].start = mid;
                if t >= mid {
                    self.swap();
                    return Ok(offset);
                }
            }
        }
        let offset = lookup(t)?;
        if offset == left.offset {
            self.slots[i].end = t;
        } else {
            self.slots[j].start = t;
            self.swap();
        }
        Ok(offset)
    }
}

/// A UTC-to-local converter for a single zone. The callback takes UTC epoch
/// milliseconds and returns milliseconds east of UTC. As in the original,
/// at most one change of offset is assumed within each 19-day probe window.
/// Probes may extend by 19 days beyond the final valid JS timestamp.
pub struct LocalDates<F> {
    offsets: Offsets,
    calendar: DateCache,
    lookup: F,
}

impl<F> LocalDates<F> {
    pub fn new(lookup: F) -> Self {
        Self {
            offsets: Offsets::default(),
            calendar: DateCache::default(),
            lookup,
        }
    }

    pub fn reset(&mut self) {
        self.offsets = Offsets::default();
        self.calendar = DateCache::default();
    }

    pub fn local(&mut self, value: f64) -> Option<Fields>
    where
        F: FnMut(i64) -> i32,
    {
        let t = time_clip(value)?;
        let offset = self
            .offsets
            .resolve(t, &mut |ms| Ok((self.lookup)(ms)))
            .expect("infallible lookup");
        self.calendar.with_offset(t as f64, offset)
    }

    pub fn try_local(&mut self, value: f64) -> io::Result<Option<Fields>>
    where
        F: FnMut(i64) -> io::Result<i32>,
    {
        let Some(t) = time_clip(value) else {
            return Ok(None);
        };
        let offset = self.offsets.resolve(t, &mut self.lookup)?;
        Ok(self.calendar.with_offset(t as f64, offset))
    }
}

/// Bind this calendar to a borrowed icudt78l/zoneinfo64.res from browsericu.dat.
/// The returned converter does not copy the bundle or access the host time zone.
pub fn icu_dates<'a>(
    bundle: &'a [u8],
    name: &str,
) -> io::Result<LocalDates<impl FnMut(i64) -> io::Result<i32> + 'a>> {
    let record = crate::icu::zone_record(bundle, name)?
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "unknown ICU timezone"))?;
    Ok(LocalDates::new(move |ms: i64| {
        let (raw, dst) = crate::icu::zone_offset(bundle, record, ms.div_euclid(1000))?;
        raw.checked_add(dst)
            .and_then(|seconds| seconds.checked_mul(1000))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid ICU offset"))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    #[test]
    fn failed_lookup_is_retried() {
        let mut fail = true;
        let mut dates = LocalDates::new(|ms| {
            if ms == PROBE && std::mem::take(&mut fail) {
                Err(io::Error::from(io::ErrorKind::InvalidData))
            } else {
                Ok(-3_600_000)
            }
        });
        assert_eq!(dates.try_local(0.).unwrap().unwrap().hour, 23);
        assert!(dates.try_local(1.).is_err());
        assert_eq!(dates.try_local(1.).unwrap().unwrap().hour, 23);
        assert!(dates.try_local(f64::NAN).unwrap().is_none());
    }

    #[test]
    fn layout_and_cached_hits() {
        assert_eq!(size_of::<Interval>(), 0x18);
        assert_eq!(offset_of!(Interval, used), 0x14);
        assert_eq!(8 + offset_of!(Offsets, clock), 0x308);
        assert_eq!(8 + offset_of!(Offsets, before), 0x310);
        assert_eq!(8 + offset_of!(Offsets, after), 0x318);
        let mut visits = Vec::new();
        let mut c = LocalDates::new(|t| {
            visits.push(t);
            10_800_000
        });
        assert!(c.local(f64::NAN).is_none());
        for v in [0., 1., 2., 120., PROBE as f64] {
            assert_eq!(c.local(v).unwrap().hour, 3);
        }
        c.offsets.clock = 0x7fff_fff5;
        c.local(99.);
        c.reset();
        c.local(10.);
        assert_eq!(visits, [0, PROBE, 99, 10]);
    }

    #[test]
    fn last_probe_is_the_actual_instant() {
        let mut visits = Vec::new();
        let mut c = LocalDates::new(|t| {
            visits.push(t);
            if t < 1 {
                0
            } else {
                3_600_000
            }
        });
        assert_eq!(c.local(0.).unwrap().hour, 0);
        assert_eq!(c.local(1.).unwrap().hour, 1);
        assert_eq!(
            visits,
            [0, PROBE, PROBE / 2, PROBE / 4, PROBE / 8, PROBE / 16, 1]
        );
    }

    #[test]
    fn eviction_reversed_order_and_transitions() {
        let zone = |t: i64| {
            if t.div_euclid(75 * MS_PER_DAY) % 2 == 0 {
                -18_000_000
            } else {
                -14_400_000
            }
        };
        let mut c = LocalDates::new(zone);
        let mut direct = DateCache::default();
        for n in 0..500 {
            let transition = ((n * 97) % 201 - 100) * 75 * MS_PER_DAY;
            for delta in [1, -1, 0, 40 * MS_PER_DAY, -2 * MS_PER_DAY, 3 * MS_PER_DAY] {
                let t = transition + delta;
                assert_eq!(
                    c.local(t as f64),
                    direct.with_offset(t as f64, zone(t)),
                    "{t}"
                );
            }
        }
    }
}
