//! Rust | browser.dll | Windows x64 | Yandex 26.11.2.1267
//! Module descriptor RVA 0x12b2e820. xConnect selects these exact strings
//! at RVAs 0x11bb5b60 and 0x11bb5b10. xBestIndex starts at RVA 0xb7ecdb0.

use std::ffi::CStr;

/// Prefix shared by xEof and xRowid in the x64 DLL. Bytes not read by
/// either callback stay opaque. xOpen allocates a larger (0x88-byte) cursor.
#[repr(C)]
pub struct CursorPrefix {
    opaque_header: [u8; 0x18],
    current: u64,
    opaque_iteration: [u8; 0x18],
    row_id: i64,
}

const _: () = assert!(std::mem::offset_of!(CursorPrefix, current) == 0x18);
const _: () = assert!(std::mem::offset_of!(CursorPrefix, row_id) == 0x38);

/// Slot 9, DLL RVA 0xb7edd70: cmp qword ptr [rcx+18h],0; sete al.
pub extern "C" fn cursor_eof(cursor: &CursorPrefix) -> i32 {
    i32::from(cursor.current == 0)
}

/// Slot 11, DLL RVA 0x79950c0: copy [rcx+38h] to [rdx], return SQLITE_OK.
pub extern "C" fn cursor_rowid(cursor: &CursorPrefix, output: &mut i64) -> i32 {
    *output = cursor.row_id;
    0
}

#[test]
fn cursor_callbacks_preserve_full_width_fields() {
    for (current, row_id, eof) in [(0, i64::MIN, 1), (1 << 63, i64::MAX, 0)] {
        let cursor = CursorPrefix {
            opaque_header: [0xff; 0x18],
            current,
            opaque_iteration: [0xff; 0x18],
            row_id,
        };
        let mut output = 0;
        assert_eq!(cursor_eof(&cursor), eof);
        assert_eq!(cursor_rowid(&cursor, &mut output), 0);
        assert_eq!(output, row_id);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Table {
    Data,
    Pointers,
}

impl Table {
    pub fn schema(self) -> &'static CStr {
        match self {
            Self::Data => c"CREATE TABLE x(  pgno INTEGER,  cell INTEGER,  field INTEGER,  value ANY,  schema TEXT HIDDEN)",
            Self::Pointers => c"CREATE TABLE x(  pgno INTEGER,  child INTEGER,  schema TEXT HIDDEN)",
        }
    }

    fn schema_column(self) -> i32 {
        match self {
            Self::Data => 4,
            Self::Pointers => 2,
        }
    }
}

pub struct Constraint {
    pub column: i32,
    pub operator: u8,
    pub usable: bool,
}

pub struct OrderTerm {
    pub column: i32,
    pub descending: bool,
}

#[derive(Debug, PartialEq)]
pub struct IndexPlan {
    pub index_number: i32,
    pub estimated_rows: i64,
    pub estimated_cost: f64,
    /// Positions in the input constraints. The schema argument precedes the page
    /// argument when present. Both selected constraints have SQLite's omit flag.
    pub schema_constraint: Option<usize>,
    pub page_constraint: Option<usize>,
    /// None means the original implementation leaves the output field untouched.
    pub order_consumed: Option<bool>,
}

pub fn best_index(
    table: Table,
    constraints: &[Constraint],
    order: &[OrderTerm],
) -> Result<IndexPlan, i32> {
    let mut schema = None;
    let mut page = None;
    for (index, constraint) in constraints.iter().enumerate() {
        if constraint.operator != 2 {
            continue;
        }
        if constraint.column == table.schema_column() {
            if !constraint.usable {
                return Err(19);
            }
            schema = Some(index);
        } else if constraint.column == 0 && constraint.usable {
            page = Some(index);
        }
    }
    let order_consumed = match (table, page, order) {
        (Table::Data, Some(_), [term]) if !term.descending => Some(matches!(term.column, 0 | 1)),
        (Table::Data, Some(_), [first, second])
            if !first.descending && first.column == 0 && !second.descending =>
        {
            Some(second.column == 1)
        }
        _ => None,
    };
    let (estimated_cost, estimated_rows) = if page.is_some() {
        (100.0, 50)
    } else {
        (100_000_000.0, 1_000_000_000)
    };
    Ok(IndexPlan {
        index_number: i32::from(schema.is_some()) | (i32::from(page.is_some()) << 1),
        estimated_rows,
        estimated_cost,
        schema_constraint: schema,
        page_constraint: page,
        order_consumed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn equal(column: i32, usable: bool) -> Constraint {
        Constraint {
            column,
            operator: 2,
            usable,
        }
    }

    fn ascending(column: i32) -> OrderTerm {
        OrderTerm {
            column,
            descending: false,
        }
    }

    #[test]
    fn schema_and_page_selectivity() {
        for (table, hidden) in [(Table::Data, 4), (Table::Pointers, 2)] {
            for mask in 0..4 {
                let mut constraints = Vec::new();
                if mask & 2 != 0 {
                    constraints.push(equal(0, true));
                }
                if mask & 1 != 0 {
                    constraints.push(equal(hidden, true));
                }
                let plan = best_index(table, &constraints, &[]).unwrap();
                assert_eq!(plan.index_number, mask);
                assert_eq!(
                    plan.estimated_rows,
                    if mask & 2 != 0 { 50 } else { 1_000_000_000 }
                );
                assert_eq!(
                    plan.estimated_cost,
                    if mask & 2 != 0 { 100.0 } else { 100_000_000.0 }
                );
            }
            assert_eq!(best_index(table, &[equal(hidden, false)], &[]), Err(19));
        }
    }

    #[test]
    fn duplicates_and_unsupported_constraints() {
        let constraints = [
            equal(4, true),
            equal(0, true),
            equal(4, true),
            equal(0, true),
            equal(0, false),
            Constraint {
                column: 4,
                operator: 4,
                usable: false,
            },
        ];
        let plan = best_index(Table::Data, &constraints, &[]).unwrap();
        assert_eq!(
            (plan.schema_constraint, plan.page_constraint),
            (Some(2), Some(3))
        );
    }

    #[test]
    fn ordering_writes_match_the_conditional_stores() {
        let page = [equal(0, true)];
        for column in -1..4 {
            let order = [ascending(column)];
            let plan = best_index(Table::Data, &page, &order).unwrap();
            assert_eq!(plan.order_consumed, Some(matches!(column, 0 | 1)));
            assert_eq!(
                best_index(Table::Pointers, &page, &order)
                    .unwrap()
                    .order_consumed,
                None
            );
            assert_eq!(
                best_index(Table::Data, &[], &order).unwrap().order_consumed,
                None
            );
        }
        for column in 0..3 {
            let order = [ascending(0), ascending(column)];
            assert_eq!(
                best_index(Table::Data, &page, &order)
                    .unwrap()
                    .order_consumed,
                Some(column == 1)
            );
        }
        let order = [
            ascending(0),
            OrderTerm {
                column: 1,
                descending: true,
            },
        ];
        assert_eq!(
            best_index(Table::Data, &page, &order)
                .unwrap()
                .order_consumed,
            None
        );
    }
}
