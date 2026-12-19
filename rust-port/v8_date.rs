//! Calendar arithmetic in browser.dll 26.11.2.1267 (x64).
//! Inputs are already numeric. No JS coercion, heap access or OS time-zone calls.
//! Algorithm cross-check: https://github.com/v8/v8/blob/main/src/date/date.cc

#[path = "v8_offset.rs"]
mod offset;
pub use offset::{icu_dates, LocalDates};

pub const MS_PER_DAY: i64 = 86_400_000;
pub const MAX_MS: i64 = 100_000_000 * MS_PER_DAY;
const MONTH_START: [i32; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];

/// TimeClip. Invalid dates have no integer representation.
pub fn time_clip(value: f64) -> Option<i64> {
    (value.abs() <= MAX_MS as f64).then(|| value as i64)
}

/// MakeDay, including the negative-month correction at RVA 0x5722956.
/// The division of the shifted year is signed and rounds toward zero.
pub fn make_day(year: f64, month: f64, date: f64) -> f64 {
    if !(-1_000_000.0..=1_000_000.0).contains(&year)
        || !(-10_000_000.0..=10_000_000.0).contains(&month)
        || !date.is_finite()
    {
        return f64::NAN;
    }
    let month = month as i32;
    let year = year as i32 + month.div_euclid(12);
    let month = month.rem_euclid(12) as usize;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let y = year + 399_999;
    let base = y * 365 + y / 4 - y / 100 + y / 400 - 146_816_163;
    let offset = MONTH_START[month] + i32::from(month > 1 && leap);
    f64::from(base + offset) + date.trunc()
}

pub fn make_time(hour: f64, minute: f64, second: f64, ms: f64) -> f64 {
    if ![hour, minute, second, ms].into_iter().all(f64::is_finite) {
        return f64::NAN;
    }
    hour.trunc() * 3_600_000.0 + minute.trunc() * 60_000.0 + second.trunc() * 1000.0 + ms.trunc()
}

/// Numeric part of Date.UTC. Missing arguments and explicit NaN differ.
pub fn date_utc(args: &[f64]) -> f64 {
    let Some(&year) = args.first() else {
        return f64::NAN;
    };
    let year = if (0.0..=99.0).contains(&year.trunc()) {
        1900.0 + year.trunc()
    } else {
        year
    };
    let arg = |i| {
        args.get(i)
            .copied()
            .unwrap_or(if i == 2 { 1.0 } else { 0.0 })
    };
    let day = make_day(year, arg(1), arg(2));
    let time = make_time(arg(3), arg(4), arg(5), arg(6));
    time_clip(day * MS_PER_DAY as f64 + time).map_or(f64::NAN, |v| v as f64)
}

/// Data at DateCache + 0x324. Only this tail is modeled.
#[repr(C)]
#[derive(Default, Debug)]
pub struct DateCache {
    valid: u8,
    days: i32,
    year: i32,
    month: i32,
    day: i32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Fields {
    pub year: i32,
    /// January = 0.
    pub month: u8,
    pub day: u8,
    /// Sunday = 0.
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub millisecond: u16,
}

impl Fields {
    /// Tagged small integers written at JSDate + 0x14..0x30.
    /// The timestamp and the isolate's cache stamp are stored separately.
    pub fn cached_smis(self) -> [i32; 7] {
        [
            self.year,
            self.month.into(),
            self.day.into(),
            self.weekday.into(),
            self.hour.into(),
            self.minute.into(),
            self.second.into(),
        ]
        .map(|v| v.wrapping_mul(2))
    }
}

impl DateCache {
    /// RVA 0x57ad5b0. Valid for the clipped day range plus a local offset.
    fn set_day(&mut self, days: i32) {
        if self.valid == 1 {
            let d = self.day + (days - self.days);
            if (1..=28).contains(&d) {
                self.days = days;
                self.day = d;
                return;
            }
        }
        // Cycle starting at a multiple of 400. The +/-1 adjustments
        // put the extra day at the start of the corresponding cycle.
        let n = days + 0x08c0_3e10;
        let cycles = n / 146097;
        let century_days = n % 146097 - 1;
        let centuries = century_days / 36524;
        let quad_days = century_days % 36524 + 1;
        let quads = quad_days / 1461;
        let year_days = quad_days % 1461 - 1;
        let years = year_days / 365;
        let year = 400 * cycles + 100 * centuries + 4 * quads + years - 400_000;
        let leap = years == 0 && (centuries == 0 || quads != 0);
        let ordinal = year_days % 365 + i32::from(leap);
        let start = |m: usize| MONTH_START[m] + i32::from(m >= 2 && leap);
        let mut month = 11;
        while ordinal < start(month) {
            month -= 1;
        }
        *self = Self {
            valid: 1,
            days,
            year,
            month: month as i32,
            day: ordinal - start(month) + 1,
        };
    }

    pub fn utc(&mut self, value: f64) -> Option<Fields> {
        self.with_offset(value, 0)
    }

    /// UTC branch of V8 ToDateString(kISODateAndTime). None corresponds to
    /// the invalid-time case for which the JS builtin raises RangeError.
    pub fn to_iso_string(&mut self, value: f64) -> Option<impl std::fmt::Display + use<>> {
        struct Iso(Fields);
        impl std::fmt::Display for Iso {
            fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                let f = self.0;
                if (0..=9999).contains(&f.year) {
                    write!(out, "{:04}", f.year)?;
                } else {
                    write!(out, "{:+07}", f.year)?;
                }
                write!(
                    out,
                    "-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
                    f.month + 1,
                    f.day,
                    f.hour,
                    f.minute,
                    f.second,
                    f.millisecond
                )
            }
        }
        self.utc(value).map(Iso)
    }

    /// The caller supplies the time-zone offset at this instant in ms, east positive.
    /// Matches the calculations following the offset call at RVA 0x57ad1ba.
    pub fn with_offset(&mut self, value: f64, offset: i32) -> Option<Fields> {
        let local = time_clip(value)? + i64::from(offset);
        let days = local.div_euclid(MS_PER_DAY) as i32;
        let ms = local.rem_euclid(MS_PER_DAY);
        self.set_day(days);
        Some(Fields {
            year: self.year,
            month: self.month as u8,
            day: self.day as u8,
            weekday: (days + 4).rem_euclid(7) as u8,
            hour: (ms / 3_600_000) as u8,
            minute: (ms / 60_000 % 60) as u8,
            second: (ms / 1000 % 60) as u8,
            millisecond: (ms % 1000) as u16,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    #[test]
    fn layout_and_tagged_fields() {
        assert_eq!(size_of::<DateCache>(), 20);
        assert_eq!(0x324 + offset_of!(DateCache, days), 0x328);
        assert_eq!(0x324 + offset_of!(DateCache, year), 0x32c);
        assert_eq!(0x324 + offset_of!(DateCache, month), 0x330);
        assert_eq!(0x324 + offset_of!(DateCache, day), 0x334);
        let mut c = DateCache::default();
        let f = c.utc(-1.9).unwrap();
        assert_eq!(f.cached_smis(), [3938, 22, 62, 6, 46, 118, 118]);
        assert_eq!(f.millisecond, 999);
        assert_eq!(c.with_offset(-1.0, 1), c.utc(0.0));
    }

    #[test]
    fn limits_leap_years_and_cache() {
        let mut c = DateCache::default();
        for (ms, y, m, d) in [
            (-MAX_MS, -271821, 3, 20),
            (MAX_MS, 275760, 8, 13),
            (0, 1970, 0, 1),
            (27 * MS_PER_DAY, 1970, 0, 28),
            (28 * MS_PER_DAY, 1970, 0, 29),
            (31 * MS_PER_DAY, 1970, 1, 1),
            (30 * MS_PER_DAY, 1970, 0, 31),
            (951782400000, 2000, 1, 29),
            (-2203891200000, 1900, 2, 1),
            (-62167219200000, 0, 0, 1),
        ] {
            let f = c.utc(ms as f64).unwrap();
            assert_eq!((f.year, f.month, f.day), (y, m, d));
        }
        for bad in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            (MAX_MS + 1) as f64,
            -((MAX_MS + 1) as f64),
        ] {
            assert!(c.utc(bad).is_none());
        }
    }

    #[test]
    fn every_day_in_full_cycle_round_trips() {
        let mut c = DateCache::default();
        for n in -146097..=0 {
            let f = c.utc((n * MS_PER_DAY) as f64).unwrap();
            assert_eq!(
                make_day(f.year.into(), f.month.into(), f.day.into()),
                n as f64
            );
        }
    }

    #[test]
    fn iso_year_formats() {
        let mut cache = DateCache::default();
        for (ms, expected) in [
            (-(MAX_MS as f64), "-271821-04-20T00:00:00.000Z"),
            (-62167219200001., "-000001-12-31T23:59:59.999Z"),
            (-62167219200000., "0000-01-01T00:00:00.000Z"),
            (253402300799999., "9999-12-31T23:59:59.999Z"),
            (253402300800000., "+010000-01-01T00:00:00.000Z"),
            (MAX_MS as f64, "+275760-09-13T00:00:00.000Z"),
        ] {
            assert_eq!(cache.to_iso_string(ms).unwrap().to_string(), expected);
        }
        assert!(cache.to_iso_string(f64::NAN).is_none());
    }

    #[test]
    fn numeric_arguments() {
        assert_eq!(date_utc(&[70.0]), 0.0);
        assert_eq!(date_utc(&[1970.0, -1.9, 32.0]), 0.0);
        assert_eq!(date_utc(&[1970., 0., 0., 24., -1., 60., -1.9]), -1.);
        assert!(date_utc(&[]).is_nan());
        assert!(date_utc(&[1970., f64::NAN]).is_nan());
        assert!(date_utc(&[1970., 0., 1., f64::INFINITY]).is_nan());
        assert_eq!(time_clip(-0.2), Some(0));
    }
}
