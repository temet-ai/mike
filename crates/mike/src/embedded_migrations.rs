use std::ffi::OsString;

use sqlx::migrate::Migrator;

const LIST_FLAG: &str = "--list-embedded-migrations";

pub(crate) use embedded::{install, print_listing};

#[cfg(not(feature = "test-seams"))]
mod embedded {
    use sqlx::migrate::Migrator;

    const DIGEST: &str = env!("MIKE_MIGRATIONS_DIGEST");

    fn migrator() -> Migrator {
        sqlx::migrate!("../mike-base/src/store/persistence/migrations")
    }

    pub(crate) fn install() {
        mike::store::persistence::migrations::install(migrator(), migrator());
    }

    pub(crate) fn print_listing() {
        print!("{}", super::listing(DIGEST, &migrator()));
    }
}

#[cfg(feature = "test-seams")]
mod embedded {
    pub(crate) fn install() {}

    pub(crate) fn print_listing() {
        println!("# a test build embeds no migrations; it reads them from its checkout");
    }
}

pub(crate) fn list_requested(args: &[OsString]) -> bool {
    matches!(args, [only] if only == LIST_FLAG)
}

#[cfg_attr(all(feature = "test-seams", not(test)), expect(dead_code))]
fn listing(digest: &str, migrator: &Migrator) -> String {
    let versions = migrator
        .iter()
        .filter(|migration| !migration.migration_type.is_down_migration())
        .map(|migration| format!("{}\n", migration.version));
    std::iter::once(format!("# digest {digest}\n"))
        .chain(versions)
        .collect()
}

#[cfg(test)]
#[path = "embedded_migrations_tests.rs"]
mod embedded_migrations_tests;
