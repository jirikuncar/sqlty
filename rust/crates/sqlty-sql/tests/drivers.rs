//! The driver definitions name only dialects the analyzer reads.

use sqlty_sql::analyzer::SqlDialect;

#[test]
fn driver_definitions_name_only_known_dialects() {
    for driver in sqlty_drivers::all() {
        let placeholders = driver.placeholders.iter().map(|(dialect, _)| *dialect);
        for dialect in driver.dialects.iter().copied().chain(placeholders) {
            assert!(
                dialect == "default" || SqlDialect::NAMES.contains(&dialect),
                "{}: unknown dialect {dialect}",
                driver.id
            );
        }
    }
}
