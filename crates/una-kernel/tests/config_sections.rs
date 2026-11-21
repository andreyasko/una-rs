//! A module's section of the configuration file is read when the process
//! starts, not first when the module reads it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use una_db::Db;
use una_kernel::{Config, Kernel, KernelOptions, Manifest, Module, Registrar, Registry};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct BookingConfig {
    seats: u32,
}

struct Booking;

impl Module for Booking {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "booking",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.config::<BookingConfig>("booking");
    }
}

async fn start(pool: &PgPool, booking: serde_json::Value) -> anyhow::Result<Kernel> {
    let mut config = Config::for_tests();
    config.sections.insert("booking".into(), booking);
    Kernel::new(
        config,
        Registry::build(&[Arc::new(Booking) as Arc<dyn Module>]).unwrap(),
        Db::from_pool(pool.clone()),
        KernelOptions::default(),
    )
    .await
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_section_of_the_wrong_type_stops_the_start(pool: PgPool) {
    let error = start(&pool, serde_json::json!({ "seats": "many" }))
        .await
        .err()
        .expect("`seats` is a number");
    assert!(
        format!("{error:#}").contains("invalid [booking] configuration"),
        "{error:#}"
    );

    // A key the module doesn't read is only logged.
    let kernel = start(&pool, serde_json::json!({ "seats": 3, "seat": 4 }))
        .await
        .expect("a valid section");
    assert_eq!(
        kernel
            .state()
            .config()
            .section::<BookingConfig>("booking")
            .unwrap()
            .seats,
        3
    );
    kernel.release_node().await;
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Venue {
    seats: u32,
    address: Option<String>,
}

/// Declares `[booking.venues.<name>]` entries, after its section or before.
struct Venues {
    section_first: bool,
}

impl Module for Venues {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "venues",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        if self.section_first {
            r.config::<BookingConfig>("venues");
        }
        r.config_entries::<Venue>("venues", "venues");
    }
}

#[test]
fn entries_are_declared_with_their_keys_on_a_section_of_the_module() {
    let registry = Registry::build(&[Arc::new(Venues {
        section_first: true,
    }) as Arc<dyn Module>])
    .unwrap();
    let [section] = registry.config_sections() else {
        panic!("one section")
    };
    let [entries] = section.entries.as_slice() else {
        panic!("one table of entries")
    };
    assert_eq!(entries.key, "venues");
    assert_eq!(
        entries.defaults,
        serde_json::json!({ "seats": 0, "address": null })
    );

    let error = Registry::build(&[Arc::new(Venues {
        section_first: false,
    }) as Arc<dyn Module>])
    .err()
    .expect("entries of a section never declared");
    assert!(
        format!("{error:#}").contains("hasn't declared"),
        "{error:#}"
    );
}
