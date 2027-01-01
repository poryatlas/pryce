use super::*;
use std::io::Read;
use std::net::TcpListener;
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

#[path = "m1_3/install.rs"]
mod install;
#[path = "m1_5_diagnostics.rs"]
mod m1_5;

const LOCAL_PROFILE: &str = "profiles/pi-work.local.toml";
const PROXY_KEYS: [&str; 9] = [
    "HTTP_PROXY",
    "http_proxy",
    "HTTPS_PROXY",
    "https_proxy",
    "ALL_PROXY",
    "all_proxy",
    "NO_PROXY",
    "no_proxy",
    "NODE_USE_ENV_PROXY",
];
const TRANSPORT: &str = "fixture-rpc-transport";
const SECRET: &str = "fixture-proxy-secret-489";
const PROBE_PI: &str = r#"#!/bin/sh
if [ "${1-}" = --rpc-fixture ]; then
    exec /bin/cat
fi
exec /usr/bin/env -0
"#;

pub(super) struct Job {
    child: Child,
    capture: Sandbox,
    deadline: Instant,
}

impl Job {
    pub(super) fn start(command: &mut Command) -> Self {
        let capture = Sandbox::new();
        let child = command
            .stdout(fs::File::create(capture.join("stdout")).unwrap())
            .stderr(fs::File::create(capture.join("stderr")).unwrap())
            .spawn()
            .unwrap_or_else(|error| panic!("{command:?}: {error}"));
        Self {
            child,
            capture,
            deadline: Instant::now() + Duration::from_secs(10),
        }
    }

    pub(super) fn finish(mut self) -> Output {
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return Output {
                    status,
                    stdout: fs::read(self.capture.join("stdout")).unwrap(),
                    stderr: fs::read(self.capture.join("stderr")).unwrap(),
                };
            }
            assert!(Instant::now() < self.deadline, "Pryce did not exit in 10 s");
            thread::sleep(Duration::from_millis(10));
        }
    }

    pub(super) fn wait_for_lock(&mut self, path: &Path, expected_mode: Option<&str>) {
        let pid = self.child.id().to_string();
        let inode = fs::metadata(path).unwrap().ino().to_string();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let locks = fs::read_to_string("/proc/locks").unwrap();
            if locks.lines().any(|line| {
                let fields: Vec<_> = line.split_whitespace().collect();
                matches!(
                    fields.as_slice(),
                    [_, "->", "FLOCK", "ADVISORY", mode, waiter, file, ..]
                        if expected_mode.is_none_or(|expected| *mode == expected) && *waiter == pid
                            && file.rsplit(':').next() == Some(inode.as_str())
                )
            }) {
                return;
            }
            assert!(
                self.child.try_wait().unwrap().is_none() && Instant::now() < deadline,
                "Pryce did not wait for a {expected_mode:?} lock on {path:?}"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn bounded(command: &mut Command) -> Output {
    Job::start(command).finish()
}

fn fixture() -> Fixture {
    let f = Fixture::new();
    fs::create_dir(f.sandbox.join("synthetic home")).unwrap();
    fs::create_dir(f.sandbox.join("fixture commands")).unwrap();
    f.init();
    f
}

fn isolated(f: &Fixture, program: impl AsRef<OsStr>) -> Command {
    let mut command = f.sandbox.command(program);
    command
        .env("HOME", f.sandbox.join("synthetic home"))
        .env("PATH", f.sandbox.join("fixture commands"))
        .stdin(Stdio::null());
    command
}

fn manage(f: &Fixture, args: &[&str]) -> Command {
    let mut command = isolated(f, PRYCE);
    command.args(args).arg("--config-dir").arg(&f.config);
    command
}

fn call(f: &Fixture, args: &[&str]) -> Output {
    bounded(&mut manage(f, args))
}

fn launch(f: &Fixture, cwd: &Path) -> Command {
    let mut command = isolated(f, f.entry());
    command.current_dir(cwd).env("T3_MCP_TRANSPORT", TRANSPORT);
    for key in PROXY_KEYS {
        command.env(key, inherited(key));
    }
    command
}

fn inherited(key: &str) -> String {
    format!("fixture-inherited-{key}")
}

fn pairs(bytes: &[u8]) -> BTreeMap<&str, &str> {
    std::str::from_utf8(bytes)
        .unwrap()
        .strip_suffix('\0')
        .unwrap()
        .split('\0')
        .map(|field| field.split_once('=').unwrap())
        .collect()
}

fn host_env(output: &Output) -> BTreeMap<&str, &str> {
    success(output);
    assert!(output.stderr.is_empty(), "{output:?}");
    let env = pairs(&output.stdout);
    assert_eq!(env.get("T3_MCP_TRANSPORT"), Some(&TRANSPORT));
    assert!(!env.contains_key("PRYCE_PROXY"));
    env
}

fn assert_inherited(output: &Output) {
    let env = host_env(output);
    for key in PROXY_KEYS {
        assert_eq!(env[key], inherited(key));
    }
}

fn assert_off(output: &Output) {
    let env = host_env(output);
    for key in PROXY_KEYS {
        assert!(!env.contains_key(key), "{key}: {env:?}");
    }
}

fn assert_named(env: &BTreeMap<&str, &str>, url: &str, bypass: Option<&str>, node: bool) {
    for key in ["HTTP_PROXY", "http_proxy", "HTTPS_PROXY", "https_proxy"] {
        assert_eq!(env.get(key), Some(&url), "{key}: {env:?}");
    }
    assert_eq!(env.get("ALL_PROXY"), env.get("all_proxy"), "{env:?}");
    assert!(env.get("ALL_PROXY").is_none_or(|value| *value == url));
    for key in ["NO_PROXY", "no_proxy"] {
        assert_eq!(env.get(key).copied(), bypass, "{key}: {env:?}");
    }
    let flag = env.get("NODE_USE_ENV_PROXY").copied();
    if node {
        assert_eq!(flag, Some("1"), "{env:?}");
    } else {
        assert!(matches!(flag, None | Some("0")), "{env:?}");
    }
}

fn no_echo(output: &Output, forbidden: &[&str]) {
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    for value in forbidden {
        assert!(!text.contains(value), "diagnostic echoed {value:?}: {text}");
        if let Some((_, authority)) = value.split_once("://") {
            assert!(
                !text.contains(authority),
                "diagnostic echoed {authority:?}: {text}"
            );
        }
    }
}

fn reject_without_writes(f: &Fixture, command: &mut Command, forbidden: &[&str]) {
    let before = snapshot(&f.sandbox.0);
    let output = bounded(command);
    failure(&output);
    no_echo(&output, forbidden);
    assert_eq!(snapshot(&f.sandbox.0), before, "{command:?}");
}

struct Probe(TcpListener);

impl Probe {
    fn new() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        Self(listener)
    }

    fn url(&self, scheme: &str) -> String {
        format!("{scheme}://{}", self.0.local_addr().unwrap())
    }

    fn connected(&self) {
        let (mut stream, _) = self.0.accept().expect("expected a loopback connection");
        stream
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        assert_eq!(stream.read(&mut [0]).unwrap(), 0, "TCP probe sent data");
        self.untouched();
    }

    fn untouched(&self) {
        assert_eq!(
            self.0.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
    }
}

fn closed_url() -> (Probe, String) {
    // Keep the port reserved on 127.0.0.1 so another fixture cannot reuse it.
    let reserved = Probe::new();
    let port = reserved.0.local_addr().unwrap().port();
    drop(TcpListener::bind(("127.0.0.2", port)).unwrap());
    (reserved, format!("http://127.0.0.2:{port}"))
}

fn proxy_def(name: &str, url: &str) -> String {
    format!("[proxies.{name}]\ncandidates = [{url:?}]\n")
}

fn local_proxy(f: &Fixture, fields: &str) {
    f.configured(&format!(
        "{LOCAL_TOML}[common]\nproxy = 'route'\n[proxies.route]\n{fields}\n"
    ));
}

fn install_probe_pi(f: &Fixture) {
    executable(&f.tools.join(SELECTED_PI), PROBE_PI);
}

fn project(f: &Fixture) -> (PathBuf, PathBuf) {
    let cwd = f.sandbox.join("test checkout");
    fs::create_dir(&cwd).unwrap();
    let output = bounded(manage(f, &["show", PROFILE]).arg("--project").arg(&cwd));
    // Show can report a project even when there is no installed Pi yet.
    let report = if output.status.success() {
        &output.stdout
    } else {
        &output.stderr
    };
    let id = std::str::from_utf8(report)
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix("Project ID: "))
        .unwrap_or_else(|| panic!("show did not identify the project: {output:?}"));
    (cwd, f.config.join(format!("projects/{id}.toml")))
}

#[test]
fn proxy_selection_layers_replace_named_definitions_and_allow_one_shot_overrides() {
    let f = fixture();
    install_probe_pi(&f);
    let lower = Probe::new();
    let upper = Probe::new();
    let lower_url = lower.url("http");
    let upper_url = upper.url("http");
    let cwd = &f.sandbox.0;
    let apply = || success(&call(&f, &["apply", PROFILE]));
    let start = || bounded(&mut launch(&f, cwd));

    write(&f.config.join("config.toml"), "[hosts.pi]\nproxy = 'off'\n");
    apply();
    assert_off(&start());

    // L2's less specific selector beats L1, and defines the complete proxy.
    f.configured(&format!(
        "{LOCAL_TOML}[common]\nproxy = 'route'\n{}no_proxy = 'internal.fixture'\nnode_use_env_proxy = false\n",
        proxy_def("route", &lower_url)
    ));
    apply();
    assert_named(
        &host_env(&start()),
        &lower_url,
        Some("internal.fixture"),
        false,
    );
    lower.connected();

    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nproxy = 'inherit'\n",
    );
    apply();
    assert_inherited(&start());
    lower.untouched();

    let override_file = f.config.join(LOCAL_PROFILE);
    write(
        &override_file,
        format!(
            "[settings]\nproxy = 'route'\n{}{}",
            proxy_def("route", &upper_url),
            proxy_def("alternate", &lower_url)
        ),
    );
    apply();
    let output = call(&f, &["show", PROFILE]);
    success(&output);
    let report = std::str::from_utf8(&output.stdout).unwrap();
    assert!(
        report.to_ascii_lowercase().contains("proxy") && report.contains("route"),
        "{report}"
    );
    assert!(
        report.contains("L4") || report.contains("pi-work.local.toml"),
        "{report}"
    );
    no_echo(&output, &[&upper_url]);
    upper.connected();
    assert_named(&host_env(&start()), &upper_url, None, true);
    upper.connected();
    lower.untouched();

    // The compiled entry continues working without the sources that selected it.
    fs::remove_file(override_file).unwrap();
    let before = snapshot(cwd);
    for policy in ["off", "inherit", "alternate", "route"] {
        let output = bounded(launch(&f, cwd).env("PRYCE_PROXY", policy));
        match policy {
            "off" => assert_off(&output),
            "inherit" => assert_inherited(&output),
            "alternate" => {
                assert_named(&host_env(&output), &lower_url, None, true);
                lower.connected();
            }
            _ => {
                assert_named(&host_env(&output), &upper_url, None, true);
                upper.connected();
            }
        }
    }
    let output = bounded(launch(&f, cwd).env("PRYCE_PROXY", SECRET));
    failure(&output);
    no_echo(&output, &[SECRET, &lower_url, &upper_url]);
    assert_named(&host_env(&start()), &upper_url, None, true);
    upper.connected();
    assert_eq!(snapshot(cwd), before);
}

#[test]
fn projects_allow_only_named_or_off_proxy_in_l6() {
    let f = fixture();
    install_probe_pi(&f);
    let checkout_proxy = Probe::new();
    let url = checkout_proxy.url("http");
    f.configured(&format!("{LOCAL_TOML}[common]\nproxy = 'inherit'\n"));
    write(&f.config.join(LOCAL_PROFILE), proxy_def("checkout", &url));
    let (cwd, local) = project(&f);
    let shared = cwd.join(".pryce.toml");
    let apply = || {
        let mut command = manage(&f, &["apply", PROFILE]);
        command.arg("--project").arg(&cwd);
        command
    };

    write(&local, "[profiles.pi-work]\nproxy = 'off'\n");
    for selector in ["common", "hosts.pi", "profiles.pi-work"] {
        write(&shared, format!("[{selector}]\nproxy = 'checkout'\n"));
        reject_without_writes(&f, &mut apply(), &[&url]);
    }
    fs::remove_file(shared).unwrap();
    for invalid in ["inherit", "undefined-fixture-proxy"] {
        write(
            &local,
            format!("[common]\nproxy = '{invalid}'\n[profiles.pi-work]\nproxy = 'off'\n"),
        );
        reject_without_writes(&f, &mut apply(), &[&url]);
    }
    write(&local, proxy_def("raw", &url));
    reject_without_writes(&f, &mut apply(), &[&url]);

    write(
        &local,
        "[common]\nproxy = 'off'\n[profiles.pi-work]\nproxy = 'checkout'\n",
    );
    success(&bounded(&mut apply()));
    let from_project = || launch(&f, &cwd);
    assert_named(&host_env(&bounded(&mut from_project())), &url, None, true);
    checkout_proxy.connected();
    assert_inherited(&bounded(from_project().env("PRYCE_PROXY", "inherit")));
    assert_inherited(&bounded(&mut launch(&f, &f.sandbox.0)));
    checkout_proxy.untouched();

    write(&local, "[profiles.pi-work]\nproxy = 'off'\n");
    success(&bounded(&mut apply()));
    assert_off(&bounded(&mut from_project()));
    checkout_proxy.untouched();
}

#[test]
fn invalid_proxy_definitions_are_rejected_even_when_unselected() {
    let f = fixture();
    install_probe_pi(&f);
    for invalid in [
        "http://127.0.0.1",
        "http://127.0.0.1:0",
        "http://127.0.0.1:65536",
        "http://127.0.0.1:fixture",
        "http://:9999",
        "http://::1:9999",
        "http://[::1:9999",
        "http://127.0.0.1:9999/",
        "http://127.0.0.1:9999?fixture-query",
        "http://127.0.0.1:9999#fixture-fragment",
        "http://fixture-user:fixture-pass@127.0.0.1:9999",
        "https://127.0.0.1:9999",
        "socks4://127.0.0.1:9999",
    ] {
        f.configured(&format!(
            "{LOCAL_TOML}[common]\nproxy = 'off'\n{}on_down = 'direct'\n",
            proxy_def("unselected", invalid)
        ));
        reject_without_writes(
            &f,
            &mut manage(&f, &["apply", PROFILE, "--dry-run"]),
            &[invalid, "fixture-pass"],
        );
    }
    for fields in [
        "candidates = []",
        "resolve_cmd = 'relative/fixture-helper'",
        "resolve_cmd = []",
        "resolve_cmd = ['/bin/sh', false]",
        "candidates = ['http://127.0.0.1:9999']\non_down = 'implicit'",
        "candidates = ['http://127.0.0.1:9999']\nnode_use_env_proxy = 'true'",
    ] {
        local_proxy(&f, fields);
        reject_without_writes(&f, &mut manage(&f, &["apply", PROFILE, "--dry-run"]), &[]);
    }
    for reserved in ["off", "inherit"] {
        f.configured(&format!(
            "{LOCAL_TOML}{}",
            proxy_def(reserved, "http://[::1]:9999")
        ));
        reject_without_writes(&f, &mut manage(&f, &["apply", PROFILE, "--dry-run"]), &[]);
    }
    f.configured(LOCAL_TOML);
    for (path, prefix) in [("config.toml", ""), (PROFILE_TOML, "host = 'pi'\n")] {
        let path = f.config.join(path);
        write(
            &path,
            format!("{prefix}{}", proxy_def("route", "http://[::1]:9999")),
        );
        reject_without_writes(&f, &mut manage(&f, &["apply", PROFILE, "--dry-run"]), &[]);
        write(&path, prefix);
    }
    local_proxy(
        &f,
        "candidates = ['http://[::1]:9999', 'socks5://127.0.0.1:9999']",
    );
    success(&call(&f, &["apply", PROFILE, "--dry-run"]));
}

#[test]
fn static_probes_are_ordered_and_only_show_and_launch_probe() {
    let f = fixture();
    install_probe_pi(&f);
    let first = Probe::new();
    let second = Probe::new();
    let first_url = first.url("http");
    let second_url = second.url("http");
    let (_reserved, down) = closed_url();
    let helper = f.sandbox.join("fixture helper");
    let marker = f.sandbox.join("helper-ran");
    executable(&helper, "#!/bin/sh\n: > \"$1\"\nexit 91\n");
    local_proxy(
        &f,
        &format!(
            "candidates = [{down:?}, {first_url:?}, {second_url:?}]\nresolve_cmd = [{helper:?}, {marker:?}]"
        ),
    );

    let before = snapshot(&f.sandbox.0);
    success(&call(&f, &["apply", PROFILE, "--dry-run"]));
    first.untouched();
    second.untouched();
    assert_eq!(snapshot(&f.sandbox.0), before);

    success(&call(&f, &["apply", PROFILE]));
    first.untouched();
    second.untouched();
    let before_show = snapshot(&f.sandbox.0);
    let shown = call(&f, &["show", PROFILE]);
    success(&shown);
    let report = String::from_utf8_lossy(&shown.stdout);
    assert!(report.contains("ms"), "{report}");
    no_echo(&shown, &[&down, &first_url, &second_url]);
    first.connected();
    second.untouched();
    assert_eq!(snapshot(&f.sandbox.0), before_show);

    let output = bounded(&mut launch(&f, &f.sandbox.0));
    assert_named(&host_env(&output), &first_url, None, true);
    first.connected();
    second.untouched();
    absent(&marker);
}

#[test]
fn actual_unreachability_can_go_direct_but_socks5_cannot() {
    let f = fixture();
    install_probe_pi(&f);
    let socks = Probe::new();
    let http = Probe::new();
    let socks_url = socks.url("socks5");
    let http_url = http.url("http");
    let (_reserved, down) = closed_url();
    let apply = || success(&call(&f, &["apply", PROFILE]));
    let start = || bounded(&mut launch(&f, &f.sandbox.0));
    let fields = format!("candidates = [{down:?}]");

    local_proxy(&f, &fields);
    apply();
    for result in [call(&f, &["show", PROFILE]), start()] {
        failure(&result);
        no_echo(&result, &[&down]);
    }

    local_proxy(&f, &format!("{fields}\non_down = 'direct'"));
    apply();
    assert_off(&start());

    local_proxy(
        &f,
        &format!("candidates = [{down:?}, {socks_url:?}]\non_down = 'direct'"),
    );
    apply();
    let shown = call(&f, &["show", PROFILE]);
    socks.connected();
    no_echo(&shown, &[&down, &socks_url]);
    let report = format!(
        "{}{}",
        String::from_utf8_lossy(&shown.stdout),
        String::from_utf8_lossy(&shown.stderr)
    )
    .to_ascii_lowercase();
    assert!(
        report.contains("unsupported") || report.contains("not support"),
        "{report}"
    );
    let result = start();
    failure(&result);
    no_echo(&result, &[&down, &socks_url]);

    local_proxy(&f, &format!("candidates = [{socks_url:?}, {http_url:?}]"));
    apply();
    assert_named(&host_env(&start()), &http_url, None, true);
    http.connected();
}

#[test]
fn helper_receives_literal_args_and_private_stdio_only_at_launch() {
    let f = fixture();
    install_probe_pi(&f);
    let proxy = Probe::new();
    let url = proxy.url("http");
    let (_reserved, down) = closed_url();
    let marker = f.sandbox.join("helper-ran");
    let helper = f.sandbox.join("fixture helper");
    executable(
        &helper,
        r#"#!/bin/sh
set -eu
[ "$1" = 'literal ; $(printf interpolated)' ]
[ -z "${OPENAI_API_KEY+x}${NPM_TOKEN+x}" ]
if IFS= read -r unexpected; then exit 71; fi
: > "$2"
printf '%s\n' 'fixture-helper-stderr' >&2
printf '%s\n' "$3"
"#,
    );
    local_proxy(
        &f,
        &format!(
            "candidates = [{down:?}]\nresolve_cmd = [{helper:?}, {:?}, {marker:?}, {url:?}]",
            "literal ; $(printf interpolated)"
        ),
    );
    let before = snapshot(&f.sandbox.0);
    success(&call(&f, &["apply", PROFILE, "--dry-run"]));
    let shown = call(&f, &["show", PROFILE]);
    success(&shown);
    no_echo(&shown, &[&down, &url, "fixture-helper-stderr"]);
    assert_eq!(snapshot(&f.sandbox.0), before);
    success(&call(&f, &["apply", PROFILE]));
    absent(&marker);
    proxy.untouched();

    let rpc = f.sandbox.join("rpc input");
    write(&rpc, "{\"type\":\"get_state\"}\n");
    let output = bounded(
        launch(&f, &f.sandbox.0)
            .env("OPENAI_API_KEY", SECRET)
            .env("NPM_TOKEN", SECRET)
            .arg("--rpc-fixture")
            .stdin(fs::File::open(&rpc).unwrap()),
    );
    success(&output);
    assert_eq!(output.stdout, fs::read(rpc).unwrap());
    assert!(output.stderr.is_empty(), "{output:?}");
    assert!(marker.is_file());
    proxy.connected();
}

#[test]
fn invalid_helper_output_never_enables_direct_mode() {
    let f = fixture();
    install_probe_pi(&f);
    let proxy = Probe::new();
    let url = proxy.url("http");
    let helper = f.sandbox.join("fixture helper");
    let contents = [
        format!("printf '%s\\n' 'http://fixture-user:{SECRET}@127.0.0.1:9999'"),
        format!("printf '%s\\n' '{url}' '{url}'"),
        format!("printf '%s%16000sX\\n' '{url}' ''"),
    ];
    // Exercise the single absolute executable form, with a space in the path.
    local_proxy(&f, &format!("resolve_cmd = {helper:?}\non_down = 'direct'"));
    for body in contents {
        executable(&helper, &format!("#!/bin/sh\n{body}\n"));
        success(&call(&f, &["apply", PROFILE]));
        let output = bounded(&mut launch(&f, &f.sandbox.0));
        failure(&output);
        no_echo(&output, &[SECRET, &url, "fixture-user"]);
        proxy.untouched();
    }
    executable(&helper, &format!("#!/bin/sh\nprintf '%s\\n' '{url}'\n"));
    let output = bounded(&mut launch(&f, &f.sandbox.0));
    assert_named(&host_env(&output), &url, None, true);
    proxy.connected();
}

#[test]
fn helper_with_descendant_holding_output_is_bounded_and_stopped() {
    let f = fixture();
    install_probe_pi(&f);
    let proxy = Probe::new();
    let url = proxy.url("http");
    let helper = f.sandbox.join("fixture helper");
    let pid_file = f.sandbox.join("helper child pid");
    executable(
        &helper,
        r#"#!/bin/sh
set -eu
printf '%s\n' "$2"
printf '%s\n' 'fixture-holder-stderr' >&2
(/bin/sleep 8; exit 0) &
printf '%s\n' "$!" > "$1"
"#,
    );
    local_proxy(
        &f,
        &format!("resolve_cmd = [{helper:?}, {pid_file:?}, {url:?}, {SECRET:?}]"),
    );
    success(&call(&f, &["apply", PROFILE]));
    absent(&pid_file);
    let began = Instant::now();
    let output = bounded(&mut launch(&f, &f.sandbox.0));
    failure(&output);
    no_echo(&output, &[SECRET, &url, "fixture-holder-stderr"]);
    proxy.untouched();
    assert!(began.elapsed() < Duration::from_secs(3), "{output:?}");

    let pid: u32 = fs::read_to_string(pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let status = format!("/proc/{pid}/stat");
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match fs::read_to_string(&status) {
            Ok(stat) if stat.rsplit_once(") ").unwrap().1.starts_with('Z') => break,
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => break,
            Err(error) => panic!("read helper descendant state: {error}"),
        }
        assert!(
            Instant::now() < deadline,
            "helper descendant is still running"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

struct SlowProbe {
    probe: Probe,
    _queued: Vec<std::net::TcpStream>,
}

impl SlowProbe {
    fn new() -> Self {
        use std::net::TcpStream;
        use std::os::fd::AsRawFd;

        unsafe extern "C" {
            fn listen(fd: i32, backlog: i32) -> i32;
        }

        let probe = Probe::new();
        let addr = probe.0.local_addr().unwrap();
        // Shrink the live Linux listener's accept queue and leave it full.
        assert_eq!(unsafe { listen(probe.0.as_raw_fd(), 1) }, 0);
        let mut queued = Vec::new();
        for _ in 0..4 {
            match TcpStream::connect_timeout(&addr, Duration::from_millis(150)) {
                Ok(stream) => queued.push(stream),
                Err(error) if error.kind() == io::ErrorKind::TimedOut => {
                    return Self {
                        probe,
                        _queued: queued,
                    };
                }
                Err(error) => panic!("fill loopback listen queue: {error}"),
            }
        }
        panic!("loopback accept queue never filled");
    }

    fn url(&self) -> String {
        self.probe.url("http")
    }
}

fn slow_candidates(url: &str, count: usize) -> String {
    format!("candidates = {:?}\non_down = 'direct'", vec![url; count])
}

fn assert_budget(output: &Output, url: &str) {
    failure(output);
    let report = String::from_utf8_lossy(&output.stderr).to_ascii_lowercase();
    assert!(report.contains("budget exhausted"), "{report}");
    assert!(
        !report.contains("direct fallback") && !report.contains("helper pending"),
        "{report}"
    );
    no_echo(output, &[url]);
}

#[test]
fn r2_final_static_probe_exhausts_resolution_budget() {
    let f = fixture();
    install_probe_pi(&f);
    let slow = SlowProbe::new();
    let url = slow.url();
    // The deadline falls inside the last probe, with no further candidate to check it.
    local_proxy(&f, &slow_candidates(&url, 10));
    success(&call(&f, &["apply", PROFILE]));

    let shown = call(&f, &["show", PROFILE]);
    let launched = bounded(&mut launch(&f, &f.sandbox.0));
    assert!(
        !shown.status.success() && !launched.status.success(),
        "show: {:?}; launch: {:?}",
        shown.status,
        launched.status
    );
    assert_budget(&shown, &url);
    assert_budget(&launched, &url);
}

#[test]
fn r2_helper_endpoint_probe_exhausts_remaining_budget() {
    let f = fixture();
    install_probe_pi(&f);
    let slow = SlowProbe::new();
    let url = slow.url();
    let helper = f.sandbox.join("fixture helper");
    let marker = f.sandbox.join("helper-ran");
    executable(&helper, "#!/bin/sh\n: > \"$1\"\nprintf '%s\\n' \"$2\"\n");
    local_proxy(
        &f,
        &format!(
            "{}\nresolve_cmd = [{helper:?}, {marker:?}, {url:?}]",
            slow_candidates(&url, 9)
        ),
    );
    success(&call(&f, &["apply", PROFILE]));

    let output = bounded(&mut launch(&f, &f.sandbox.0));
    assert!(
        marker.is_file(),
        "the helper must receive the remaining budget: {output:?}"
    );
    assert_budget(&output, &url);
}

#[test]
fn r2_show_rejects_budget_exhaustion_even_with_pending_helper() {
    let f = fixture();
    install_probe_pi(&f);
    let slow = SlowProbe::new();
    let url = slow.url();
    let helper = f.sandbox.join("fixture helper");
    let marker = f.sandbox.join("helper-ran");
    executable(&helper, "#!/bin/sh\n: > \"$1\"\nexit 91\n");
    local_proxy(
        &f,
        &format!(
            "{}\nresolve_cmd = [{helper:?}, {marker:?}]",
            slow_candidates(&url, 11)
        ),
    );

    let output = call(&f, &["show", PROFILE]);
    absent(&marker);
    assert_budget(&output, &url);
}

#[test]
fn r2_in_budget_probe_can_resolve_localhost_or_go_direct() {
    let f = fixture();
    install_probe_pi(&f);
    let slow = SlowProbe::new();
    let url = slow.url();
    let proxy = Probe::new();
    let named = format!("http://localhost:{}", proxy.0.local_addr().unwrap().port());
    local_proxy(
        &f,
        &format!("candidates = [{url:?}, {named:?}]\non_down = 'direct'"),
    );
    success(&call(&f, &["apply", PROFILE]));
    let output = bounded(&mut launch(&f, &f.sandbox.0));
    assert_named(&host_env(&output), &named, None, true);
    proxy.connected();

    local_proxy(&f, &slow_candidates(&url, 1));
    success(&call(&f, &["apply", PROFILE]));
    let shown = call(&f, &["show", PROFILE]);
    success(&shown);
    assert!(
        String::from_utf8_lossy(&shown.stdout).contains("direct fallback"),
        "{shown:?}"
    );
    assert_off(&bounded(&mut launch(&f, &f.sandbox.0)));
}

#[test]
fn r2_helper_failure_timeout_and_socks5_never_go_direct() {
    let f = fixture();
    install_probe_pi(&f);
    let http = Probe::new();
    let socks = Probe::new();
    let url = http.url("http");
    let unsupported = socks.url("socks5");
    let helper = f.sandbox.join("fixture helper");
    local_proxy(&f, &format!("resolve_cmd = {helper:?}\non_down = 'direct'"));
    success(&call(&f, &["apply", PROFILE]));
    for (body, expected) in [
        (format!("printf '%s\\n' '{url}'\nexit 91"), "helper failed"),
        (
            format!("printf '%s\\n' '{url}'\nexec /bin/sleep 4"),
            "helper timed out",
        ),
        (format!("printf '%s\\n' '{unsupported}'"), "unsupported"),
    ] {
        executable(&helper, &format!("#!/bin/sh\n{body}\n"));
        let output = bounded(&mut launch(&f, &f.sandbox.0));
        failure(&output);
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(expected),
            "{output:?}"
        );
        no_echo(&output, &[&url, &unsupported]);
        http.untouched();
        socks.untouched();
    }
}

#[test]
fn r2_show_probes_only_the_effective_l6_proxy() {
    let f = fixture();
    install_probe_pi(&f);
    let (checkout, local) = project(&f);
    let base = Probe::new();
    let project_proxy = Probe::new();
    let base_url = base.url("http");
    let project_url = project_proxy.url("http");
    f.configured(&format!(
        "{LOCAL_TOML}[common]\nproxy = 'base'\n{}{}",
        proxy_def("base", &base_url),
        proxy_def("checkout", &project_url)
    ));
    write(&local, "[profiles.pi-work]\nproxy = 'checkout'\n");

    let output = bounded(
        manage(&f, &["show", PROFILE])
            .arg("--project")
            .arg(&checkout),
    );
    success(&output);
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(report.contains("Project proxy checkout: L6"), "{report}");
    no_echo(&output, &[&base_url, &project_url]);
    project_proxy.connected();
    base.untouched();
}

pub(super) fn watch_reads(paths: &[PathBuf]) -> std::os::fd::OwnedFd {
    use std::ffi::{CString, c_char, c_int};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    unsafe extern "C" {
        fn inotify_init1(flags: c_int) -> c_int;
        fn inotify_add_watch(fd: c_int, path: *const c_char, mask: u32) -> c_int;
    }

    const O_CLOEXEC: c_int = 0x80000;
    const IN_ACCESS: u32 = 0x01;
    const IN_OPEN: u32 = 0x20;
    let fd = unsafe { inotify_init1(O_CLOEXEC) };
    assert!(fd >= 0, "inotify: {}", io::Error::last_os_error());
    let watch = unsafe { OwnedFd::from_raw_fd(fd) };
    for path in paths {
        let name = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        let id =
            unsafe { inotify_add_watch(watch.as_raw_fd(), name.as_ptr(), IN_OPEN | IN_ACCESS) };
        assert!(id >= 0, "inotify {path:?}: {}", io::Error::last_os_error());
    }
    watch
}

pub(super) fn assert_unread(watch: &std::os::fd::OwnedFd) {
    use std::ffi::{c_int, c_short, c_ulong};
    use std::os::fd::AsRawFd;

    #[repr(C)]
    struct PollFd {
        fd: c_int,
        events: c_short,
        revents: c_short,
    }
    unsafe extern "C" {
        fn poll(fds: *mut PollFd, count: c_ulong, timeout: c_int) -> c_int;
    }
    const POLLIN: c_short = 1;
    let mut fd = PollFd {
        fd: watch.as_raw_fd(),
        events: POLLIN,
        revents: 0,
    };
    assert_eq!(
        unsafe { poll(&mut fd, 1, 0) },
        0,
        "unexpected access to a watched source or native Pi file"
    );
}

#[derive(Clone, Copy)]
enum ShowCase {
    Interrupted,
    InvalidProxy,
    InvalidProject,
    UnreadableProject,
    MissingProject,
    MovedWithInvalidProject,
    ForeignOwner,
    InvalidOwner,
}

fn show_with_publication_error(case: ShowCase) {
    use ShowCase::*;

    let mut f = fixture();
    install_probe_pi(&f);
    let (checkout, local) = project(&f);
    let proxy = Probe::new();
    let url = proxy.url("http");
    let helper = f.sandbox.join("fixture helper");
    let marker = f.sandbox.join("helper-ran");
    executable(&helper, "#!/bin/sh\n: > \"$1\"\nexit 91\n");
    let config = |candidate: &str, bin: &Path| {
        format!(
            r#"data_dir = {:?}
tools_dir = {:?}
bin_dir = {bin:?}
[common]
model = 'fixture'
proxy = 'route'
[models.fixture]
id = 'fixture-model'
account = 'fixture'
[accounts.fixture]
provider = 'fixture-gateway'
mode = 'secret'
protocol = 'openai-completions'
base_url = 'http://127.0.0.1:9/v1'
secret = 'fixture-key'
[proxies.route]
candidates = [{candidate:?}]
resolve_cmd = [{helper:?}, {marker:?}]
"#,
            f.data, f.tools
        )
    };
    f.configured(&config(&url, &f.bin));
    write(&local, "[profiles.pi-work]\nproxy = 'route'\n");
    let secret = f.config.join("secrets.toml");
    write(&secret, format!("fixture-key = '{SECRET}'\n"));
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
    success(&bounded(
        manage(&f, &["apply", PROFILE])
            .arg("--project")
            .arg(&checkout),
    ));
    let owner = f.data.join(OWNER);
    let root = f.data.join(ROOT);
    let auth = root.join("auth.json");
    let models = root.join("models.json");
    for path in [&secret, &auth, &models] {
        write(path, format!("malformed {SECRET}\n"));
    }

    let invalid_url = format!("http://fixture-user:{SECRET}@127.0.0.1:9");
    let shared = checkout.join(".pryce.toml");
    let id = local.file_stem().unwrap().to_str().unwrap();
    let project_id = format!("Project ID: {id}");
    let invalid_l5 = "[profiles.pi-work]\nproxy = 'off'\n";
    let mut watched = vec![secret, auth, models];
    let (applied, status, primary, detail) = match case {
        Interrupted | InvalidProxy | InvalidProject => {
            mark_v1_publishing(&f);
            let (status, detail) = match case {
                InvalidProxy => {
                    f.configured(&config(&invalid_url, &f.bin));
                    ("invalid", "invalid proxy candidate")
                }
                InvalidProject => {
                    write(&local, "[profiles.pi-work]\nproxy = 'inherit'\n");
                    ("invalid", "invalid proxy selection")
                }
                _ => ("valid", "Project proxy route: L6"),
            };
            ("unknown", status, "publication is incomplete", detail)
        }
        UnreadableProject | MissingProject | MovedWithInvalidProject => {
            f.configured(&config(&url, &f.sandbox.join("moved launch bin")));
            let (status, detail) = match case {
                UnreadableProject => {
                    // A symlink is rejected as unreadable even when tests run as root.
                    let target = f.sandbox.join("linked project source");
                    write(&target, invalid_l5);
                    symlink(&target, &shared).unwrap();
                    watched.push(target);
                    ("unknown", "L5 .pryce.toml: path changed")
                }
                MissingProject => {
                    fs::remove_dir(&checkout).unwrap();
                    ("unknown", "cannot resolve project directory")
                }
                _ => {
                    write(&shared, invalid_l5);
                    ("invalid", "proxy selection is unsupported in L5")
                }
            };
            (
                "outdated",
                status,
                "published Profile configuration changed",
                detail,
            )
        }
        ForeignOwner | InvalidOwner => {
            write(&shared, invalid_l5);
            watched.extend([checkout.clone(), shared, local.clone()]);
            let primary = if matches!(case, ForeignOwner) {
                f.config = f.sandbox.join("foreign config");
                write(&f.config.join(PROFILE_TOML), "host = 'pi'\n");
                let foreign_secret = f.config.join("secrets.toml");
                write(&foreign_secret, format!("malformed {SECRET}\n"));
                fs::set_permissions(&foreign_secret, fs::Permissions::from_mode(0o600)).unwrap();
                let foreign_local = f.config.join("projects").join(local.file_name().unwrap());
                write(&foreign_local, "[profiles.pi-work]\nproxy = 'inherit'\n");
                watched.extend([foreign_secret, foreign_local]);
                "owned by another config directory"
            } else {
                write(&owner, "invalid ownership record\n");
                "invalid ownership record"
            };
            f.configured(&config(&invalid_url, &f.bin));
            ("unknown", "unknown", primary, primary)
        }
    };
    let before = snapshot(&f.sandbox.0);
    let watch = watch_reads(&watched);
    let output = bounded(
        manage(&f, &["show", PROFILE])
            .arg("--project")
            .arg(&checkout),
    );
    assert_unread(&watch);
    proxy.untouched();
    absent(&marker);
    assert_eq!(snapshot(&f.sandbox.0), before);
    failure(&output);
    no_echo(&output, &[SECRET, &url, &invalid_url, "fixture-user"]);
    let report = String::from_utf8_lossy(&output.stderr);
    for required in [
        &format!("Applied: {applied}"),
        &format!("Config: {status}"),
        "Pi: ready",
        primary,
        detail,
    ] {
        assert!(report.contains(required), "{report}");
    }
    if matches!(case, ForeignOwner | InvalidOwner) {
        for suppressed in [
            "Project ID:",
            "Project root:",
            "L5 .pryce.toml",
            "L6 projects/",
            "invalid proxy candidate",
            "invalid proxy selection",
        ] {
            assert!(!report.contains(suppressed), "{report}");
        }
    } else {
        if !matches!(case, MissingProject) {
            assert!(report.contains(&project_id), "{report}");
        }
        if matches!(case, InvalidProject) {
            assert!(report.contains("L6"), "{report}");
        }
        if status != "valid" {
            assert!(
                report.find(primary).unwrap() < report.find(detail).unwrap(),
                "{report}"
            );
        }
    }
}

#[test]
fn r2_show_reports_invalid_proxy_during_interrupted_publication() {
    show_with_publication_error(ShowCase::InvalidProxy);
}

#[test]
fn r2_show_reports_invalid_project_during_interrupted_publication() {
    show_with_publication_error(ShowCase::InvalidProject);
}

#[test]
fn r2_show_reports_valid_source_and_project_during_interrupted_publication() {
    show_with_publication_error(ShowCase::Interrupted);
}

#[test]
fn show_distinguishes_unreadable_and_missing_projects_after_a_path_change() {
    for case in [ShowCase::UnreadableProject, ShowCase::MissingProject] {
        show_with_publication_error(case);
    }
}

#[test]
fn show_preserves_path_change_diagnostic_with_an_invalid_project() {
    show_with_publication_error(ShowCase::MovedWithInvalidProject);
}

#[test]
fn show_reports_ownership_failure_before_reading_project_sources() {
    for case in [ShowCase::ForeignOwner, ShowCase::InvalidOwner] {
        show_with_publication_error(case);
    }
}
