use crate::{Result, ensure, valid_name};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    env,
    ffi::{c_int, c_uint},
    fmt::{self, Write},
    io::{self, Read},
    net::{IpAddr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs},
    os::{
        fd::OwnedFd,
        unix::{net::UnixStream, process::CommandExt},
    },
    path::Path,
    process::{Command, Stdio},
    slice,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const TCP_LIMIT: Duration = Duration::from_millis(100);
const HELPER_LIMIT: Duration = Duration::from_millis(500);
const TOTAL_LIMIT: Duration = Duration::from_secs(1);
const PROXY_ENV: [&str; 6] = [
    "HTTP_PROXY",
    "http_proxy",
    "HTTPS_PROXY",
    "https_proxy",
    "ALL_PROXY",
    "all_proxy",
];
const NO_PROXY: [&str; 2] = ["NO_PROXY", "no_proxy"];
const NODE_PROXY: [&str; 2] = ["NODE_USE_ENV_PROXY", "node_use_env_proxy"];
const UNSUPPORTED: &str =
    "SOCKS5 proxy unsupported by Pi and npm. Add a reachable HTTP proxy or select off explicitly.";
const BUDGET: &str =
    "proxy resolution budget exhausted. Reduce the number of proxy candidates or check local DNS.";
const HELPER_FAILED: &str =
    "proxy helper failed. Check the configured executable and its arguments.";
const HELPER_OUTPUT: &str =
    "invalid proxy helper output. Print one HTTP or SOCKS5 host:port URL on a single line.";

pub type Proxies = BTreeMap<String, Proxy>;

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Proxy {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    candidates: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resolve_cmd: Option<Helper>,
    #[serde(default, skip_serializing_if = "OnDown::is_fail")]
    on_down: OnDown,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    no_proxy: Option<String>,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    node_use_env_proxy: bool,
}

impl fmt::Debug for Proxy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Proxy").finish_non_exhaustive()
    }
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged)]
enum Helper {
    Program(String),
    Argv(Vec<String>),
}

impl Helper {
    fn argv(&self) -> &[String] {
        match self {
            Self::Program(program) => slice::from_ref(program),
            Self::Argv(argv) => argv,
        }
    }
}

#[derive(Clone, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum OnDown {
    #[default]
    Fail,
    Direct,
}

impl OnDown {
    fn is_fail(&self) -> bool {
        *self == Self::Fail
    }
}

fn yes() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

fn host_port(value: &str, require_port: bool) -> Option<(&str, u16)> {
    let (host, suffix) = if let Some(rest) = value.strip_prefix('[') {
        let (host, suffix) = rest.split_once(']')?;
        host.parse::<Ipv6Addr>().ok()?;
        (host, suffix)
    } else {
        let host = value.split(':').next()?;
        let valid = host
            .strip_suffix('.')
            .unwrap_or(host)
            .split('.')
            .all(|label| {
                !label.is_empty()
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            });
        valid.then_some((host, &value[host.len()..]))?
    };
    if suffix.is_empty() && !require_port {
        return Some((host, 0));
    }
    let digits = suffix.strip_prefix(':')?;
    let port = digits.parse().ok()?;
    (port != 0 && digits.bytes().all(|byte| byte.is_ascii_digit())).then_some((host, port))
}

pub fn authority(value: &str, require_port: bool) -> bool {
    host_port(value, require_port).is_some()
}

fn endpoint(value: &str) -> Option<(bool, &str, u16)> {
    let (scheme, address) = value.split_once("://")?;
    let http = match scheme {
        "http" => true,
        "socks5" => false,
        _ => return None,
    };
    let (host, port) = host_port(address, true)?;
    Some((http, host, port))
}

pub fn validate(proxies: &Proxies, choice: Option<&str>) -> Result<()> {
    for (name, proxy) in proxies {
        if !valid_name(name) || matches!(name.as_str(), "off" | "inherit") {
            return Err(
                "invalid proxy name. Use a valid name distinct from off and inherit.".into(),
            );
        }
        if proxy.candidates.is_empty() && proxy.resolve_cmd.is_none() {
            return Err("empty proxy definition. Set candidates or resolve_cmd.".into());
        }
        if proxy
            .candidates
            .iter()
            .any(|candidate| endpoint(candidate).is_none())
        {
            return Err("invalid proxy candidate. Use an HTTP or SOCKS5 host:port URL without credentials, path, query or fragment.".into());
        }
        if let Some(helper) = &proxy.resolve_cmd {
            let argv = helper.argv();
            if !argv.first().is_some_and(|arg| Path::new(arg).is_absolute())
                || argv.iter().any(|arg| arg.contains('\0'))
            {
                return Err("invalid proxy helper. Use an absolute executable path or an argument array starting with that path.".into());
            }
        }
        if proxy
            .no_proxy
            .as_ref()
            .is_some_and(|value| value.chars().any(char::is_control))
        {
            return Err(
                "invalid proxy bypass list. Use a no_proxy string without control characters."
                    .into(),
            );
        }
    }
    if choice.is_some_and(|name| !matches!(name, "off" | "inherit") && !proxies.contains_key(name))
    {
        return Err("unknown proxy selection. Choose a defined proxy, off or inherit.".into());
    }
    Ok(())
}

fn check_budget(deadline: Instant) -> Result<Instant> {
    let now = Instant::now();
    (now < deadline).then_some(now).ok_or_else(|| BUDGET.into())
}

fn probe(host: &str, port: u16, deadline: Instant) -> Result<bool> {
    let started = check_budget(deadline)?;
    let result = reachable(host, port, deadline.min(started + TCP_LIMIT));
    check_budget(deadline)?;
    result
}

fn reachable(host: &str, port: u16, deadline: Instant) -> Result<bool> {
    let connect = |addr| {
        let remaining = deadline.saturating_duration_since(Instant::now());
        !remaining.is_zero()
            && TcpStream::connect_timeout(&addr, remaining).is_ok()
            && Instant::now() < deadline
    };
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(connect(SocketAddr::new(ip, port)));
    }
    if Instant::now() >= deadline {
        return Ok(false);
    }
    // The worker only resolves. The caller owns the deadline and any TCP connection.
    let (tx, rx) = mpsc::channel();
    let host = host.to_owned();
    thread::Builder::new()
        .spawn(move || {
            let _ = tx.send((host.as_str(), port).to_socket_addrs());
        })
        .map_err(|_| "proxy DNS worker unavailable. Check local process limits and retry.")?;
    Ok(rx
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .is_ok_and(|result| {
            result.is_ok_and(|addrs| addrs.take_while(|_| Instant::now() < deadline).any(connect))
        }))
}

// Linux siginfo_t is 128 bytes. Only si_signo is needed to detect an exit.
#[repr(C, align(8))]
struct SignalInfo {
    signal: c_int,
    rest: [c_int; 31],
}

unsafe extern "C" {
    fn kill(pid: c_int, signal: c_int) -> c_int;
    fn waitid(kind: c_int, pid: c_uint, info: *mut SignalInfo, flags: c_int) -> c_int;
}

fn exited(pid: u32) -> io::Result<bool> {
    let mut info = SignalInfo {
        signal: 0,
        rest: [0; 31],
    };
    // P_PID=1, WNOHANG|WEXITED|WNOWAIT: keep leader waitable so PGID cannot be reused before kill.
    if unsafe { waitid(1, pid, &mut info, 1 | 4 | 0x0100_0000) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info.signal != 0)
}

fn helper_line(mut output: UnixStream, pid: u32, deadline: Instant) -> Result<String> {
    let mut bytes = [0; 1025];
    let mut len = 0;
    let mut eof = false;
    while Instant::now() < deadline {
        if !eof {
            match output.read(&mut bytes[len..]) {
                Ok(0) => eof = true,
                Ok(read) => {
                    len += read;
                    ensure(len < bytes.len(), HELPER_OUTPUT)?;
                    continue;
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) => {}
                Err(_) => return Err(HELPER_FAILED.into()),
            }
        }
        if eof && exited(pid).map_err(|_| HELPER_FAILED)? {
            let text = std::str::from_utf8(&bytes[..len]).map_err(|_| HELPER_OUTPUT)?;
            return Ok(text
                .strip_suffix("\r\n")
                .or_else(|| text.strip_suffix('\n'))
                .unwrap_or(text)
                .to_owned());
        }
        thread::sleep(
            Duration::from_millis(2).min(deadline.saturating_duration_since(Instant::now())),
        );
    }
    Err("proxy helper timed out. Check that it exits promptly and closes its output.".into())
}

fn resolve_helper(helper: &Helper, deadline: Instant) -> Result<String> {
    let deadline = deadline.min(check_budget(deadline)? + HELPER_LIMIT);
    let (output, writer) = UnixStream::pair().map_err(|_| HELPER_FAILED)?;
    output.set_nonblocking(true).map_err(|_| HELPER_FAILED)?;
    let (program, args) = helper.argv().split_first().ok_or(HELPER_FAILED)?;
    let mut child = Command::new(program)
        .args(args)
        .env_clear()
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::from(OwnedFd::from(writer)))
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| HELPER_FAILED)?;
    let result = helper_line(output, child.id(), deadline);
    // The child is the leader of its own group and has not been reaped (SIGKILL = 9).
    unsafe { kill(-(child.id() as c_int), 9) };
    if result.is_ok() {
        ensure(
            child.wait().is_ok_and(|status| status.success()),
            HELPER_FAILED,
        )?;
    } else if matches!(child.try_wait(), Ok(None)) {
        // Even a task stuck in the kernel must not hold up launch after the deadline.
        let _ = thread::Builder::new().spawn(move || {
            let _ = child.wait();
        });
    }
    result
}

fn resolve<'a>(proxy: &'a Proxy, mut report: Option<&mut String>) -> Result<Option<Cow<'a, str>>> {
    let start = Instant::now();
    let deadline = start + TOTAL_LIMIT;
    let mut unsupported = false;
    for (index, candidate) in proxy.candidates.iter().enumerate() {
        let started = Instant::now();
        let (http, host, port) = endpoint(candidate).expect("validated proxy candidate");
        let reachable = probe(host, port, deadline)?;
        if let Some(report) = report.as_deref_mut() {
            let state = if reachable {
                "reachable"
            } else {
                "unreachable"
            };
            let capability = if http { "" } else { " (SOCKS5 unsupported)" };
            let _ = write!(
                report,
                "candidate {} TCP {state}{capability} ({} ms), ",
                index + 1,
                started.elapsed().as_millis()
            );
        }
        if http && reachable {
            if let Some(report) = report {
                report.truncate(report.len() - 2);
            }
            return Ok(Some(Cow::Borrowed(candidate)));
        }
        unsupported |= !http;
    }
    check_budget(deadline)?;
    if let Some(helper) = &proxy.resolve_cmd {
        if let Some(report) = report {
            report.push_str("helper pending at launch");
            return Ok(None);
        }
        let result = resolve_helper(helper, deadline);
        check_budget(deadline)?;
        let candidate = result?;
        let (http, host, port) = endpoint(&candidate).ok_or(HELPER_OUTPUT)?;
        ensure(http, UNSUPPORTED)?;
        if probe(host, port, deadline)? {
            return Ok(Some(Cow::Owned(candidate)));
        }
    }
    ensure(!unsupported, UNSUPPORTED)?;
    if proxy.on_down.is_fail() {
        return Err(format!(
            "proxy TCP unreachable ({} ms). Check the proxy service or configure another HTTP candidate.",
            start.elapsed().as_millis()
        ));
    }
    if let Some(report) = report {
        report.push_str("direct fallback");
    }
    Ok(None)
}

pub fn show(proxies: &Proxies, choice: Option<&str>) -> Result<(&'static str, String)> {
    validate(proxies, choice)?;
    let choice = match choice {
        None | Some("inherit") => return Ok(("inherit", "inherit".into())),
        Some("off") => return Ok(("off", "off".into())),
        Some(choice) => choice,
    };
    let proxy = &proxies[choice];
    let mut report = String::new();
    let status = match resolve(proxy, Some(&mut report)) {
        Ok(Some(_)) => "ready",
        Ok(None) if proxy.resolve_cmd.is_some() => "pending",
        Ok(None) => "fallback",
        Err(error) => return Err(report + &error),
    };
    Ok((status, report))
}

pub fn configure(
    command: &mut Command,
    proxies: &Proxies,
    choice: Option<&str>,
    install: bool,
) -> Result<()> {
    validate(proxies, choice)?;
    command.env_remove("PRYCE_PROXY");
    let choice = choice.unwrap_or("inherit");
    let keys = PROXY_ENV.into_iter().chain(NO_PROXY).chain(NODE_PROXY);
    if choice == "inherit" {
        if install {
            command.envs(keys.filter_map(|key| env::var_os(key).map(|value| (key, value))));
        }
        return Ok(());
    }
    for key in keys {
        command.env_remove(key);
    }
    if let Some(proxy) = proxies.get(choice)
        && let Some(endpoint) = resolve(proxy, None)?
    {
        command.envs(PROXY_ENV.map(|key| (key, endpoint.as_ref())));
        if let Some(value) = &proxy.no_proxy {
            command.envs(NO_PROXY.map(|key| (key, value)));
        }
        if proxy.node_use_env_proxy {
            command.env("NODE_USE_ENV_PROXY", "1");
        }
    }
    Ok(())
}
