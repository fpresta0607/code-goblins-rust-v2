#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

#[allow(dead_code)]
#[path = "fixtures/chromium.rs"]
mod chromium;

use chromium::FixtureArchive;
use futures_util::FutureExt;
use goblins_core::browser::{Chromium, InstallStatus};
use serde_json::{Value, json};
use std::{
    ffi::CStr,
    fs,
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
};
use tokio::net::TcpListener;

const UNREACHABLE: &str = "Network is unreachable";
const REFUSED: &str = "Connection refused";
const MIB: u64 = 1024 * 1024;

struct Sandboxed {
    root: tempfile::TempDir,
    chromium: Arc<Chromium>,
}

impl Sandboxed {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let archive = FixtureArchive::stand_in();
        let chromium = chromium::chromium(root.path(), archive.release, archive);
        assert_eq!(chromium.install().await, InstallStatus::Ready);
        Self { root, chromium }
    }

    async fn probe(&self, method: &str, parameters: Value) -> Value {
        chromium::probe(&self.chromium, method, parameters).await
    }

    async fn connect(&self, address: &str, port: u16) -> String {
        let result = self
            .probe("Probe.connect", json!({"host": address, "port": port}))
            .await;
        result["result"].as_str().unwrap().to_owned()
    }
}

fn non_loopback_addresses() -> Vec<Ipv4Addr> {
    let mut found = Vec::new();
    let mut interfaces: *mut libc::ifaddrs = std::ptr::null_mut();
    assert_eq!(unsafe { libc::getifaddrs(&mut interfaces) }, 0);
    let mut current = interfaces;
    while !current.is_null() {
        let interface = unsafe { &*current };
        let name = unsafe { CStr::from_ptr(interface.ifa_name) };
        if !interface.ifa_addr.is_null()
            && unsafe { (*interface.ifa_addr).sa_family } == libc::AF_INET as u16
            && name.to_bytes() != b"lo"
        {
            let address = unsafe { *(interface.ifa_addr as *const libc::sockaddr_in) };
            found.push(Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr)));
        }
        current = interface.ifa_next;
    }
    unsafe { libc::freeifaddrs(interfaces) };
    found
}

#[tokio::test]
async fn the_browser_namespace_reaches_no_address_but_its_own_loopback() {
    let sandboxed = Sandboxed::new().await;
    let host_addresses = non_loopback_addresses();
    assert!(
        !host_addresses.is_empty(),
        "this test needs a non-loopback address on the machine"
    );
    let any_interface = TcpListener::bind(SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), 0))
        .await
        .unwrap();
    let port = any_interface.local_addr().unwrap().port();
    let engine_loopback = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let loopback_port = engine_loopback.local_addr().unwrap().port();

    let mut reached = Vec::new();
    for address in &host_addresses {
        reached.push(sandboxed.connect(&address.to_string(), port).await);
    }
    for address in ["169.254.169.254", "192.0.2.1", "198.51.100.7", "100.64.0.1"] {
        reached.push(sandboxed.connect(address, port).await);
    }
    let engine = sandboxed.connect("127.0.0.1", loopback_port).await;

    assert!(
        reached.iter().all(|result| result == UNREACHABLE),
        "{reached:?}"
    );
    assert_eq!(engine, REFUSED);
    assert!(
        any_interface.accept().now_or_never().is_none(),
        "the browser reached the host"
    );
    assert!(engine_loopback.accept().now_or_never().is_none());
}

#[tokio::test]
async fn the_sandbox_has_no_new_privileges_a_syscall_filter_resource_limits_and_capped_scratch() {
    let sandboxed = Sandboxed::new().await;

    let report = sandboxed.probe("Probe.sandbox", json!({})).await;

    assert_eq!(report["no_new_privs"], "1");
    assert_eq!(report["seccomp"], "2");
    assert_eq!(report["limits"]["Max open files"], json!(["8192", "8192"]));
    assert_eq!(report["limits"]["Max processes"], json!(["2048", "2048"]));
    assert_eq!(
        report["limits"]["Max data size"],
        json!(["8589934592", "8589934592"])
    );
    assert_eq!(report["limits"]["Max core file size"], json!(["0", "0"]));
    assert_eq!(report["tmp_bytes"], 256 * MIB);
    assert_eq!(report["profile_bytes"], 512 * MIB);
}

#[tokio::test]
async fn a_denied_syscall_fails_with_a_permission_error_while_ordinary_ones_run() {
    let sandboxed = Sandboxed::new().await;

    let report = sandboxed.probe("Probe.sandbox", json!({})).await;

    for denied in ["unshare", "keyctl", "ptrace", "mount"] {
        assert_eq!(
            report["syscalls"][denied],
            json!([-1, libc::EPERM]),
            "{denied}"
        );
    }
    assert!(report["syscalls"]["getpid"][0].as_i64().unwrap() > 0);
}

#[tokio::test]
async fn the_filter_rejects_privileged_and_cross_process_calls() {
    let sandboxed = Sandboxed::new().await;
    let calls = [
        ("pidfd_getfd", 438),
        ("pidfd_open", 434),
        ("kcmp", 312),
        ("syslog", 103),
        ("process_madvise", 440),
        ("memfd_secret", 447),
        ("landlock_create_ruleset", 444),
        ("landlock_add_rule", 445),
        ("landlock_restrict_self", 446),
        ("acct", 163),
        ("quotactl", 179),
        ("quotactl_fd", 443),
        ("settimeofday", 164),
        ("clock_settime", 227),
        ("clock_adjtime", 305),
        ("adjtimex", 159),
        ("sethostname", 170),
        ("setdomainname", 171),
        ("modify_ldt", 154),
        ("iopl", 172),
        ("ioperm", 173),
        ("personality", 135),
        ("fanotify_init", 300),
        ("name_to_handle_at", 303),
        ("vhangup", 153),
        ("lookup_dcookie", 212),
        ("nfsservctl", 180),
        ("uselib", 134),
    ];

    let report = sandboxed
        .probe(
            "Probe.restrictions",
            json!({"numbers":calls.map(|(_, number)| number), "sockets":[]}),
        )
        .await;

    let missed: Vec<_> = calls
        .into_iter()
        .filter(|(_, number)| report[number.to_string()] != libc::EPERM)
        .collect();
    assert!(missed.is_empty(), "{missed:?}");
}

#[tokio::test]
async fn internet_sockets_require_stream_or_datagram_and_a_permitted_protocol() {
    let sandboxed = Sandboxed::new().await;
    let cases = [
        (libc::SOCK_STREAM | libc::SOCK_CLOEXEC, libc::IPPROTO_TCP, 0),
        (
            libc::SOCK_DGRAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            libc::IPPROTO_UDP,
            0,
        ),
        (libc::SOCK_RAW, libc::IPPROTO_TCP, libc::EPROTONOSUPPORT),
        (libc::SOCK_STREAM, libc::IPPROTO_SCTP, libc::EPROTONOSUPPORT),
        (libc::SOCK_DGRAM, libc::IPPROTO_ICMP, libc::EPROTONOSUPPORT),
        (libc::SOCK_SEQPACKET, 0, libc::EPROTONOSUPPORT),
    ];
    for family in [libc::AF_INET, libc::AF_INET6] {
        let sockets = cases.map(|(kind, protocol, _)| [family, kind, protocol]);

        let report = sandboxed
            .probe(
                "Probe.restrictions",
                json!({"numbers":[], "sockets":sockets}),
            )
            .await;

        for (kind, protocol, expected) in cases {
            assert_eq!(
                report[format!("{family}/{kind}/{protocol}")],
                expected,
                "{report}"
            );
        }
    }
}

#[tokio::test]
async fn an_inheritable_descriptor_does_not_reach_the_browser() {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    let sandboxed = Sandboxed::new().await;
    let file = tempfile::tempfile().unwrap();
    let descriptor = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_DUPFD, 128) };
    assert!(descriptor >= 128);
    let inherited = unsafe { OwnedFd::from_raw_fd(descriptor) };
    let path = format!("/proc/self/fd/{descriptor}");

    let report = sandboxed
        .probe("Probe.sandbox", json!({"paths":[path]}))
        .await;
    drop(inherited);

    assert_eq!(report["visible"], json!([]));
}

#[tokio::test]
async fn only_local_and_ip_socket_families_are_available() {
    let sandboxed = Sandboxed::new().await;
    let report = sandboxed.probe("Probe.sandbox", json!({})).await;
    let calls = &report["syscalls"];

    for family in [
        libc::AF_VSOCK,
        libc::AF_PACKET,
        libc::AF_BLUETOOTH,
        libc::AF_NETLINK,
    ] {
        for syscall in [libc::SYS_socket, libc::SYS_socketpair] {
            assert_eq!(
                calls[format!("{syscall}/{family}")],
                libc::EAFNOSUPPORT,
                "{calls}"
            );
        }
    }
    for family in [libc::AF_UNIX, libc::AF_INET, libc::AF_INET6] {
        assert_eq!(calls[format!("41/{family}")], 0);
    }
    assert_eq!(calls["53/1"], 0);
}

#[tokio::test]
async fn async_io_userfaultfd_and_new_namespaces_are_denied() {
    let sandboxed = Sandboxed::new().await;
    let report = sandboxed.probe("Probe.sandbox", json!({})).await;
    let calls = &report["syscalls"];

    for name in [
        "io_uring_setup",
        "io_uring_enter",
        "io_uring_register",
        "userfaultfd",
    ] {
        assert_eq!(calls[name], json!([-1, libc::EPERM]), "{name}: {calls}");
    }
    assert_eq!(calls["clone3"], json!([-1, libc::ENOSYS]));
    for flag in [
        0x80,
        libc::CLONE_NEWNS,
        libc::CLONE_NEWCGROUP,
        libc::CLONE_NEWUTS,
        libc::CLONE_NEWIPC,
        libc::CLONE_NEWUSER,
        libc::CLONE_NEWPID,
        libc::CLONE_NEWNET,
    ] {
        assert_eq!(
            calls[format!("clone/{flag}")],
            json!([-1, libc::EPERM]),
            "{flag}"
        );
    }
}

#[tokio::test]
async fn the_sandbox_shows_only_the_install_one_proxy_socket_and_a_scratch_profile() {
    let sandboxed = Sandboxed::new().await;
    let owner = tempfile::tempdir_in(std::env::var_os("HOME").unwrap()).unwrap();
    let sentinels = [
        owner.path().join("sentinel"),
        sandboxed.root.path().join("sentinel"),
    ];
    for sentinel in &sentinels {
        fs::write(sentinel, "private").unwrap();
    }

    let report = sandboxed
        .probe(
            "Probe.sandbox",
            json!({"paths": sentinels.map(|path| path.to_string_lossy().into_owned())}),
        )
        .await;
    let writes = sandboxed.probe("Probe.write", json!({})).await;

    assert_eq!(report["visible"], json!([]));
    assert_eq!(report["environment"], json!(["HOME"]));
    assert_eq!(report["home"], "/profile");
    assert_eq!(writes["/chromium/new-file"], "Read-only file system");
    assert_ne!(writes["/proxy.sock"], "written");
    assert_eq!(writes["/profile/new-file"], "written");
    assert_eq!(writes["/tmp/new-file"], "written");
}
