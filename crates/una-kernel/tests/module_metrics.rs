//! A module outside the tree describes its own metrics.
//!
//! One test, alone in its binary: the recorder is the process's.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use sqlx::PgPool;
use una_db::Db;
use una_kernel::telemetry::{MetricKind, MetricSpec};
use una_kernel::{Config, Kernel, KernelOptions, Manifest, Module, Registrar, Registry};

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
        r.metric(MetricSpec {
            name: "booking_seats_taken_total",
            kind: MetricKind::Counter,
            labels: &[],
            help: "Seats taken.",
        });
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_modules_metric_is_exported_with_its_help(pool: PgPool) {
    let handle = una_kernel::telemetry::install_metrics().unwrap();
    let kernel = Kernel::new(
        Config::for_tests(),
        Registry::build(&[Arc::new(Booking) as Arc<dyn Module>]).unwrap(),
        Db::from_pool(pool.clone()),
        KernelOptions {
            metrics: Some(handle.clone()),
            ..KernelOptions::default()
        },
    )
    .await
    .unwrap();
    metrics::counter!("booking_seats_taken_total").increment(1);

    let text = handle.render();
    assert!(
        text.contains("# HELP booking_seats_taken_total Seats taken.\n"),
        "{text}"
    );
    assert!(
        text.contains("# TYPE booking_seats_taken_total counter\n"),
        "{text}"
    );
    kernel.release_node().await;
}
