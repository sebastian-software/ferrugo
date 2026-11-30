use std::io::Write;
#[cfg(unix)]
use std::time::{SystemTime, UNIX_EPOCH};

use super::*;

const FIXTURE_ARGS: [&str; 4] = [
    "--exact",
    "benchmark_process_tests::child_fixture",
    "--ignored",
    "--nocapture",
];
const FIXTURE_MODE: &str = "FERRUGO_BENCHMARK_TEST_MODE";
const HEARTBEAT_PATH: &str = "FERRUGO_BENCHMARK_TEST_HEARTBEAT";

fn fixture_modes() -> impl Iterator<Item = Option<TimeMeasurementMode>> {
    std::iter::once(None).chain(time_measurement_mode(Path::new("/usr/bin/time")).map(Some))
}

fn run_fixture(
    mode: &str,
    heartbeat: &Path,
    timeout: Duration,
    time_mode: Option<TimeMeasurementMode>,
) -> ProcessMeasurement {
    run_measured_process_once(
        &env::current_exe().expect("locate benchmark test executable"),
        &FIXTURE_ARGS.map(OsString::from),
        &[
            (FIXTURE_MODE.into(), mode.into()),
            (HEARTBEAT_PATH.into(), heartbeat.as_os_str().into()),
        ],
        timeout,
        time_mode,
    )
    .expect("measure benchmark test fixture")
}

#[test]
fn noisy_renderers_keep_the_exit_status_rss_and_diagnostic_tail() {
    for time_mode in fixture_modes() {
        for (mode, exit_code) in [("noisy-success", 0), ("noisy-failure", 7)] {
            let measurement = run_fixture(mode, Path::new(""), Duration::from_secs(5), time_mode);
            assert_eq!(measurement.success, exit_code == 0, "{mode} {time_mode:?}");
            assert_eq!(measurement.exit_status, Some(exit_code));
            assert_eq!(measurement.peak_rss_bytes.is_some(), time_mode.is_some());
            assert_eq!(measurement.stderr.len(), BENCHMARK_STDERR_LIMIT);
            assert!(!measurement.stderr.contains("old benchmark message"));
            assert!(measurement.stderr.contains("last benchmark message"));
            assert_eq!(
                parse_render_error_class(&measurement.stderr),
                (exit_code != 0).then_some("malformed")
            );
        }
    }
}

#[test]
#[cfg(unix)]
fn timed_out_renderers_stop_descendants_even_if_the_leader_exited() {
    for time_mode in fixture_modes() {
        for mode in ["wait-for-heartbeat", "leave-heartbeat-running"] {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system time after Unix epoch")
                .as_nanos();
            let heartbeat = env::temp_dir().join(format!(
                "ferrugo-benchmark-heartbeat-{}-{nonce}",
                std::process::id()
            ));
            let measurement = run_fixture(mode, &heartbeat, Duration::from_secs(1), time_mode);
            let stopped =
                fs::metadata(&heartbeat).expect("renderer descendant should have started");
            thread::sleep(Duration::from_millis(150));
            let later = fs::metadata(&heartbeat).expect("read renderer heartbeat after timeout");
            fs::remove_file(&heartbeat).expect("remove renderer heartbeat");

            assert!(!measurement.success, "{mode} {time_mode:?}");
            assert_eq!(measurement.exit_status, None);
            assert_eq!(measurement.peak_rss_bytes, None);
            assert_eq!(measurement.stderr, "process exceeded 1s timeout");
            assert!(stopped.len() > 0, "renderer descendant wrote a heartbeat");
            assert_eq!(
                stopped.len(),
                later.len(),
                "renderer descendant survived the timeout"
            );
        }
    }
}

#[test]
#[ignore = "invoked in a subprocess by benchmark runner tests"]
fn child_fixture() {
    let Ok(mode) = env::var(FIXTURE_MODE) else {
        return;
    };
    match mode.as_str() {
        "noisy-success" | "noisy-failure" => {
            let mut stdout = io::stdout().lock();
            let mut stderr = io::stderr().lock();
            writeln!(stderr, "old benchmark message").expect("write early diagnostic");
            let chunk = [b'x'; 64 * 1024];
            for _ in 0..64 {
                stdout.write_all(&chunk).expect("write benchmark stdout");
                stderr.write_all(&chunk).expect("write benchmark stderr");
            }
            writeln!(stderr, "\nlast benchmark message").expect("write trailing diagnostic");
            if mode == "noisy-failure" {
                writeln!(stderr, "render error [malformed]: sample failure")
                    .expect("write render failure");
                std::process::exit(7);
            }
        }
        "wait-for-heartbeat" | "leave-heartbeat-running" => {
            let mut heartbeat = Command::new(env::current_exe().expect("locate test executable"))
                .args(FIXTURE_ARGS)
                .env(FIXTURE_MODE, "heartbeat")
                .spawn()
                .expect("spawn renderer descendant");
            if mode == "leave-heartbeat-running" {
                std::process::exit(0);
            }
            heartbeat.wait().expect("wait for renderer descendant");
        }
        "heartbeat" => {
            let path = env::var_os(HEARTBEAT_PATH).expect("benchmark fixture heartbeat path");
            let mut heartbeat = fs::File::create(path).expect("create renderer heartbeat");
            for _ in 0..150 {
                heartbeat
                    .write_all(b".")
                    .expect("record renderer heartbeat");
                thread::sleep(Duration::from_millis(20));
            }
        }
        _ => panic!("unknown benchmark fixture mode {mode}"),
    }
}
