//! CLI contract tests for published ferrugo commands.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

fn ferrugo<I, S>(args: I) -> Output
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    Command::new(env!("CARGO_BIN_EXE_ferrugo"))
        .args(args)
        .output()
        .expect("ferrugo binary should run")
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn fixture(name: &str) -> PathBuf {
    workspace_root().join("fixtures/generated").join(name)
}

fn unique_target_path(label: &str, extension: &str) -> PathBuf {
    let dir = workspace_root().join("target/cli-contract");
    std::fs::create_dir_all(&dir).expect("target/cli-contract should be created");
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after Unix epoch")
        .as_nanos();
    dir.join(format!(
        "{label}-{}-{nanos}.{extension}",
        std::process::id()
    ))
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn built_cli_should_print_help_and_version_contract() {
    let help = ferrugo(["--help"]);
    assert!(
        help.status.success(),
        "help should succeed, stderr: {}",
        stderr(&help)
    );
    let help_stdout = stdout(&help);
    assert!(help_stdout.contains("Usage: ferrugo"));
    assert!(help_stdout.contains("render-native"));
    assert!(help_stdout.contains("trace-native"));

    let version = ferrugo(["--version"]);
    assert!(
        version.status.success(),
        "version should succeed, stderr: {}",
        stderr(&version)
    );
    assert_eq!(
        stdout(&version).trim(),
        format!("ferrugo {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn built_cli_should_render_with_default_and_explicit_native_commands() {
    let input = fixture("text-page.pdf");

    for command in ["render", "render-native"] {
        let output_path = unique_target_path(command, "png");
        let output = ferrugo([
            OsString::from(command),
            input.as_os_str().to_os_string(),
            OsString::from("--max-edge"),
            OsString::from("96"),
            OsString::from("--output"),
            output_path.as_os_str().to_os_string(),
        ]);

        assert!(
            output.status.success(),
            "{command} should succeed, stderr: {}",
            stderr(&output)
        );
        let png = std::fs::read(&output_path).expect("render should write PNG output");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));

        if command == "render" {
            assert!(stderr(&output).contains("render backend: native"));
        }
    }
}

#[test]
fn built_cli_should_emit_stable_json_shapes_for_report_commands() {
    let input = fixture("text-page.pdf");

    let trace = ferrugo([
        OsString::from("trace-native"),
        input.as_os_str().to_os_string(),
        OsString::from("--max-edge"),
        OsString::from("64"),
        OsString::from("--max-events"),
        OsString::from("8"),
    ]);
    assert!(
        trace.status.success(),
        "trace-native should succeed, stderr: {}",
        stderr(&trace)
    );
    let trace_stdout = stdout(&trace);
    assert!(trace_stdout.contains("\"trace_kind\": \"native-render-trace\""));
    assert!(trace_stdout.contains("\"render\": {\"status\":\"rendered\""));
    assert!(trace_stdout.contains("\"operator_summary\""));

    let fallback_summary = ferrugo([
        OsString::from("summarize-fallbacks"),
        input.as_os_str().to_os_string(),
        OsString::from("--max-edge"),
        OsString::from("64"),
    ]);
    assert!(
        fallback_summary.status.success(),
        "summarize-fallbacks should succeed, stderr: {}",
        stderr(&fallback_summary)
    );
    let summary_stdout = stdout(&fallback_summary);
    assert!(summary_stdout.contains("\"schema_version\": 1"));
    assert!(summary_stdout.contains("\"native_rendered\": 1"));
    assert!(summary_stdout.contains("\"fallback_required\": 0"));
}

#[test]
fn built_cli_should_report_durable_usage_failures() {
    let output = ferrugo([
        OsString::from("render-native"),
        fixture("text-page.pdf").as_os_str().to_os_string(),
    ]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("usage error: missing --output path"));
}

#[test]
fn built_cli_should_reject_removed_pdfium_binding_commands() {
    for command in [
        "render-pdfium",
        "render-isolated",
        "render-worker",
        "compare-metadata",
        "benchmark-pdfium",
    ] {
        let output = ferrugo([command]);

        assert!(!output.status.success());
        assert!(stderr(&output).contains("usage error: unknown command"));
    }
}

#[cfg(unix)]
#[test]
fn built_cli_should_stop_renderer_on_interrupt_and_termination() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::process::Stdio;
    use std::thread;
    use std::time::{Duration, Instant};

    use nix::sys::signal::{killpg, Signal};
    use nix::unistd::Pid;

    let root = unique_target_path("benchmark-signal", "dir");
    fs::create_dir(&root).expect("create benchmark signal fixture directory");
    let renderer = root.join("renderer");
    fs::write(
        &renderer,
        r#"#!/bin/sh
if [ "$1" = --version ]; then
    printf '0.1.0\n'
    exit 0
fi
(
    tick=0
    while [ "$tick" -lt 150 ]; do
        printf .
        /bin/sleep 0.02
        tick=$((tick + 1))
    done
) >> "$FERRUGO_TEST_HEARTBEAT" &
wait
"#,
    )
    .expect("write benchmark renderer fixture");
    fs::set_permissions(&renderer, fs::Permissions::from_mode(0o755))
        .expect("make benchmark renderer fixture executable");

    for direct in [false, true] {
        for (signal, inherited_ignore) in [
            (Signal::SIGHUP, false),
            (Signal::SIGINT, false),
            (Signal::SIGQUIT, false),
            (Signal::SIGTERM, false),
            (Signal::SIGHUP, true),
            (Signal::SIGINT, true),
        ] {
            let heartbeat = root.join(format!("heartbeat-{direct}-{signal}-{inherited_ignore}"));
            let shell_script = match (signal, inherited_ignore) {
                (Signal::SIGHUP, true) => "trap '' HUP; exec \"$@\"",
                (Signal::SIGINT, true) => "trap '' INT; exec \"$@\"",
                _ => "ulimit -c 0; exec \"$@\"",
            };
            let mut command = Command::new("/bin/sh");
            command
                .args(["-c", shell_script, "sh", env!("CARGO_BIN_EXE_ferrugo")])
                .arg("benchmark-matrix")
                .arg(fixture("text-page.pdf"))
                .args([
                    "--backend",
                    "ghostscript",
                    "--mode",
                    "cold-process",
                    "--timeout",
                    "15",
                    "--ghostscript",
                ])
                .arg(&renderer)
                .arg("--artifact-dir")
                .arg(&root)
                .env("FERRUGO_TEST_HEARTBEAT", &heartbeat)
                .stdout(Stdio::null())
                .process_group(0);
            if direct {
                // /usr/bin/time's capability probe uses `true` from PATH.
                command.env("PATH", &root);
            }
            let mut child = command
                .spawn()
                .expect("start benchmark CLI in its own foreground group");
            let pgid = Pid::from_raw(child.id() as i32);

            let started = Instant::now();
            while !fs::metadata(&heartbeat).is_ok_and(|file| file.len() > 0) {
                if started.elapsed() > Duration::from_secs(5) {
                    let _ = killpg(pgid, Signal::SIGKILL);
                    let _ = child.wait();
                    panic!("benchmark renderer did not start");
                }
                thread::sleep(Duration::from_millis(10));
            }
            killpg(pgid, signal).expect("signal the benchmark CLI group");
            let terminating_signal = if inherited_ignore {
                thread::sleep(Duration::from_millis(150));
                assert!(child.try_wait().expect("poll benchmark CLI").is_none());
                killpg(pgid, Signal::SIGTERM).expect("terminate the benchmark CLI group");
                Signal::SIGTERM
            } else {
                signal
            };

            let signaled = Instant::now();
            let status = loop {
                if let Some(status) = child.try_wait().expect("poll benchmark CLI") {
                    break status;
                }
                if signaled.elapsed() > Duration::from_secs(2) {
                    let _ = killpg(pgid, Signal::SIGKILL);
                    let _ = child.wait();
                    panic!("benchmark CLI did not exit after signal {signal}");
                }
                thread::sleep(Duration::from_millis(10));
            };
            let stopped = fs::metadata(&heartbeat).expect("renderer heartbeat").len();
            thread::sleep(Duration::from_millis(150));
            let later = fs::metadata(&heartbeat)
                .expect("later renderer heartbeat")
                .len();
            assert_eq!(
                status.signal(),
                Some(terminating_signal as i32),
                "direct renderer = {direct}"
            );
            assert_eq!(
                stopped, later,
                "renderer survived signal {terminating_signal}"
            );
        }
    }

    fs::remove_dir_all(root).expect("remove benchmark signal fixture directory");
}
