// SPDX-License-Identifier: GPL-3.0-or-later
//! What the process may still do while it reads what strangers send: Landlock limits the files and
//! forbids TCP, seccomp forbids the system calls an attacker would want next. Neither needs any
//! setup, and both hold until the process ends.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, Result};
use landlock::{
    ABI, Access, AccessFs, AccessNet, NetPort, Ruleset, RulesetAttr, RulesetCreatedAttr, RulesetStatus, Scope,
};
use seccompiler::{
    BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter, SeccompRule,
    apply_filter_all_threads,
};

fn directory(variable: &str, fallback: &str) -> Option<PathBuf> {
    let set = std::env::var_os(variable).filter(|v| !v.is_empty()).map(PathBuf::from);
    set.or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(fallback)))
}

/// What a call needs to reach.
#[derive(Default)]
pub struct Needs {
    pub cameras: Vec<PathBuf>,
    pub translations: Option<PathBuf>,
    /// A window: the two sockets of the desktop, fonts, themes and the place for its own state.
    pub window: bool,
    /// The folder of the debug log, which is rotated in it.
    pub log: Option<PathBuf>,
    /// Where the reports of both sides of a call are kept.
    pub records: Option<PathBuf>,
    /// The settings file, where the window may change the guest page: this file alone, which has
    /// to exist, is read and written.
    pub settings: Option<PathBuf>,
}

/// Limits the files this thread and every thread started by it can reach. Returns "full",
/// "partial" or "none", as far as the kernel enforces it.
pub fn files(needs: &Needs) -> &'static str {
    level(restrict(needs))
}

fn level(restricted: Result<RulesetStatus>) -> &'static str {
    match restricted {
        Ok(RulesetStatus::FullyEnforced) => "full",
        Ok(RulesetStatus::PartiallyEnforced) => "partial",
        Ok(RulesetStatus::NotEnforced) | Err(_) => "none",
    }
}

/// The same for the process which sends notifications (`post.rs`): it reads what a name lookup and
/// TLS load late, writes nothing and reaches `port` over TCP, besides DNS on port 53. UDP is only
/// limited from Landlock V10 on; older kernels report "partial". Landlock knows no host names, so
/// which services those are is for the process to check.
pub fn sender(port: u16) -> &'static str {
    level(restrict_sender(port))
}

/// Where the window keeps what it remembers; None without a home directory.
pub fn state_dir() -> Option<PathBuf> {
    directory("XDG_STATE_HOME", ".local/state").map(|d| d.join("amsel"))
}

/// The sockets of the compositor and of PipeWire, as their libraries find them.
fn sockets() -> Vec<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let runtime = set("XDG_RUNTIME_DIR");
    let below = |dir: &Option<PathBuf>, name: PathBuf| match dir {
        _ if name.is_absolute() => Some(name),
        Some(dir) => Some(dir.join(name)),
        None => None,
    };
    let wayland = below(&runtime, set("WAYLAND_DISPLAY").unwrap_or_else(|| "wayland-0".into()));
    let pipewire = below(
        &set("PIPEWIRE_RUNTIME_DIR").or_else(|| runtime.clone()),
        set("PIPEWIRE_REMOTE").unwrap_or_else(|| "pipewire-0".into()),
    );
    wayland.into_iter().chain(pipewire).collect()
}

fn restrict(needs: &Needs) -> Result<RulesetStatus> {
    // V9 adds `ResolveUnix`: without it a socket with a path, such as the session bus, stays open
    // to `connect`. It is part of `all` only, and no path below XDG_RUNTIME_DIR is writable. UDP
    // rights (V10) are not handled, a call needs them. Older kernels report "partial".
    let abi = ABI::V9;
    let (read, all) = (AccessFs::from_read(abi), AccessFs::from_all(abi));
    let mut readable: Vec<PathBuf> =
        ["/usr", "/etc", "/proc", "/sys", "/lib", "/lib64", "/bin", "/dev"].map(PathBuf::from).into();
    readable.extend(std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from));
    readable.extend(directory("XDG_DATA_HOME", ".local/share").map(|d| d.join("gstreamer-1.0")));
    for variable in ["GST_PLUGIN_PATH", "GST_PLUGIN_SYSTEM_PATH", "LIBVA_DRIVERS_PATH"] {
        if let Some(value) = std::env::var_os(variable) {
            readable.extend(std::env::split_paths(&value));
        }
    }
    readable.extend(needs.translations.clone());
    let mut writable: Vec<PathBuf> = ["/dev/dri", "/dev/null"].map(PathBuf::from).into();
    writable.extend(needs.cameras.iter().cloned());
    writable.extend(needs.log.clone());
    if let Some(records) = &needs.records {
        let _ = std::fs::create_dir_all(records);
        writable.push(records.clone());
    }
    let mut caches = vec!["gstreamer-1.0", "mesa_shader_cache"];
    let mut connect = Vec::new();
    if needs.window {
        connect = sockets();
        let config = directory("XDG_CONFIG_HOME", ".config");
        readable.extend(
            ["gtk-4.0", "fontconfig", "pipewire"].iter().filter_map(|name| Some(config.as_ref()?.join(name))),
        );
        let data = directory("XDG_DATA_HOME", ".local/share");
        readable
            .extend(["fonts", "icons", "themes"].iter().filter_map(|name| Some(data.as_ref()?.join(name))));
        let home = std::env::var_os("HOME").map(PathBuf::from);
        readable.extend(
            [".fonts", ".icons", ".themes"].iter().filter_map(|name| Some(home.as_ref()?.join(name))),
        );
        caches.push("fontconfig");
        // The fonts Amsel brings, wherever it is installed.
        readable.extend(crate::font::folder());
        if let Some(state) = state_dir() {
            let _ = std::fs::create_dir_all(&state);
            writable.push(state);
        }
    }
    if let Some(cache) = directory("XDG_CACHE_HOME", ".cache") {
        // GStreamer writes its registry and Mesa its shaders there; what does not exist now cannot
        // be made later, and Mesa says so on the screen.
        for name in &caches {
            let _ = std::fs::create_dir_all(cache.join(name));
        }
        writable.extend(caches.iter().chain(&["mesa_shader_cache_db"]).map(|d| cache.join(d)));
    }
    let file = AccessFs::ReadFile | AccessFs::WriteFile | AccessFs::Truncate;
    // Paths which do not exist are left out.
    let status = Ruleset::default()
        .handle_access(all)?
        .handle_access(AccessNet::from_all(abi))?
        .scope(Scope::from_all(abi))?
        .create()?
        .add_rules(landlock::path_beneath_rules(readable, read))?
        .add_rules(landlock::path_beneath_rules(writable, all))?
        .add_rules(landlock::path_beneath_rules(connect, AccessFs::ResolveUnix))?
        .add_rules(landlock::path_beneath_rules(needs.settings.iter(), file))?
        .restrict_self()?;
    Ok(status.ruleset)
}

fn restrict_sender(port: u16) -> Result<RulesetStatus> {
    // Unlike a call, this process needs UDP for names alone, which V10 can say.
    let abi = ABI::V10;
    // /etc/resolv.conf often points into one of the folders in /run.
    let readable = [
        "/usr",
        "/lib",
        "/lib64",
        "/etc/gai.conf",
        "/etc/host.conf",
        "/etc/hosts",
        "/etc/ld.so.cache",
        "/etc/nsswitch.conf",
        "/etc/resolv.conf",
        "/run/NetworkManager",
        "/run/resolvconf",
        "/run/systemd/resolve",
    ];
    let status = Ruleset::default()
        .handle_access(AccessFs::from_all(abi))?
        .handle_access(AccessNet::from_all(abi))?
        .scope(Scope::from_all(abi))?
        .create()?
        .add_rules(landlock::path_beneath_rules(readable, AccessFs::from_read(abi)))?
        .add_rule(NetPort::new(port, AccessNet::ConnectTcp))?
        .add_rule(NetPort::new(53, AccessNet::ConnectTcp | AccessNet::ConnectSendUdp))?
        // A socket which only asks gets a port of the kernel's choice.
        .add_rule(NetPort::new(0, AccessNet::BindUdp))?
        .restrict_self()?;
    Ok(status.ruleset)
}

/// System calls with which a taken over process would start programs, look into others, change
/// what it sees or load code into the kernel.
const DENIED: [i64; 22] = [
    libc::SYS_execve,
    libc::SYS_execveat,
    libc::SYS_ptrace,
    libc::SYS_process_vm_readv,
    libc::SYS_process_vm_writev,
    libc::SYS_mount,
    libc::SYS_umount2,
    libc::SYS_unshare,
    libc::SYS_setns,
    libc::SYS_pivot_root,
    libc::SYS_chroot,
    libc::SYS_bpf,
    libc::SYS_perf_event_open,
    libc::SYS_keyctl,
    libc::SYS_add_key,
    libc::SYS_request_key,
    libc::SYS_userfaultfd,
    libc::SYS_io_uring_setup,
    libc::SYS_kexec_load,
    libc::SYS_init_module,
    libc::SYS_finit_module,
    libc::SYS_open_by_handle_at,
];

/// Marks a system call number of the x32 interface.
#[cfg(target_arch = "x86_64")]
const X32: i64 = 0x4000_0000;

/// SMC as a family and as a protocol, in the numbering of `linux/socket.h` and `linux/in.h`,
/// which libc lacks.
const AF_SMC: libc::c_int = 43;
const IPPROTO_SMC: libc::c_int = 256;

/// Sockets which nothing here needs: Unix sockets, and MPTCP and SMC, which reach an ordinary TCP
/// server without Landlock looking. Each is told by the family or the protocol of `socket`.
const SOCKETS: [(u8, libc::c_int); 4] =
    [(0, libc::AF_UNIX), (0, AF_SMC), (2, libc::IPPROTO_MPTCP), (2, IPPROTO_SMC)];

/// Forbids these calls and the sockets of `SOCKETS` to all threads. Everything else stays
/// allowed: graphics
/// drivers differ from computer to computer, so a list of allowed calls would break calls somewhere.
pub fn calls() -> Result<()> {
    #[allow(unused_mut)]
    let mut rules: BTreeMap<i64, Vec<SeccompRule>> = DENIED.iter().map(|&n| (n, Vec::new())).collect();
    // The kernel takes the x32 numbers as well, where some calls have numbers of their own.
    #[cfg(target_arch = "x86_64")]
    for n in DENIED.iter().copied().chain([520, 521, 528, 539, 540, 545]) {
        rules.insert(n | X32, Vec::new());
    }
    // Kernels before Landlock V9 leave sockets with a path open, and through the session bus a taken
    // over process could start programs. What needs a Unix socket has opened it by now.
    let mut sockets = Vec::new();
    for (argument, value) in SOCKETS {
        let is = SeccompCondition::new(argument, SeccompCmpArgLen::Dword, SeccompCmpOp::Eq, value as u64)?;
        sockets.push(SeccompRule::new(vec![is])?);
    }
    #[cfg(target_arch = "x86_64")]
    rules.insert(libc::SYS_socket | X32, sockets.clone());
    rules.insert(libc::SYS_socket, sockets);
    let filter = SeccompFilter::new(
        rules,
        SeccompAction::Allow,
        SeccompAction::Errno(libc::EPERM as u32),
        std::env::consts::ARCH.try_into().context("architecture")?,
    )?;
    let program: BpfProgram = filter.try_into()?;
    apply_filter_all_threads(&program)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;
    use std::net::{TcpStream, UdpSocket};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::process::Command;

    use super::*;

    const INSIDE: &str = "AMSEL_SANDBOX_TEST";

    #[test]
    fn a_window_reads_the_fonts_which_amsel_brings() {
        if std::env::var_os(INSIDE).is_none() {
            let name = "sandbox::tests::a_window_reads_the_fonts_which_amsel_brings";
            let run = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name, "--nocapture"])
                .env(INSIDE, "1")
                .output()
                .unwrap();
            print!("{}", String::from_utf8_lossy(&run.stdout));
            eprint!("{}", String::from_utf8_lossy(&run.stderr));
            assert!(run.status.success() && String::from_utf8_lossy(&run.stdout).contains("1 passed"));
            return;
        }
        let font = crate::font::folder().unwrap().join("atkinson_400.ttf");
        let own = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        if files(&Needs { window: true, ..Default::default() }) == "none" {
            eprintln!("BLOCKED: this kernel has no Landlock");
            return;
        }
        std::fs::read(font).unwrap();
        assert_eq!(std::fs::read(own).unwrap_err().kind(), ErrorKind::PermissionDenied);
    }

    /// The restrictions cannot be lifted again, so they are tried in a process of their own.
    #[test]
    fn a_restricted_process_keeps_only_what_a_call_needs() {
        if std::env::var_os(INSIDE).is_none() {
            let name = "sandbox::tests::a_restricted_process_keeps_only_what_a_call_needs";
            let run = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name, "--nocapture"])
                .env(INSIDE, "1")
                .output()
                .unwrap();
            print!("{}", String::from_utf8_lossy(&run.stdout));
            eprint!("{}", String::from_utf8_lossy(&run.stderr));
            assert!(run.status.success() && String::from_utf8_lossy(&run.stdout).contains("1 passed"));
            return;
        }
        let own = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        assert!(std::fs::read(own).is_ok());
        let path = std::env::temp_dir().join(format!("amsel-test-{}.sock", std::process::id()));
        let _listener = UnixListener::bind(&path).unwrap();
        UnixStream::connect(&path).unwrap();
        let log = std::env::temp_dir().join(format!("amsel-test-log-{}", std::process::id()));
        std::fs::create_dir_all(&log).unwrap();
        // The settings file lies in a folder where nothing else may be touched.
        let settings = log.with_extension("conf");
        std::fs::create_dir_all(&settings).unwrap();
        let (file, beside) = (settings.join("amsel.conf"), settings.join("beside"));
        std::fs::write(&file, b"").unwrap();
        std::fs::write(&beside, b"x").unwrap();
        let needs = Needs { log: Some(log.clone()), settings: Some(file.clone()), ..Default::default() };
        let level = files(&needs);
        if level == "none" {
            eprintln!("BLOCKED: this kernel has no Landlock");
            return;
        }
        calls().unwrap();
        let denied = |e: std::io::Error| assert_eq!(e.kind(), ErrorKind::PermissionDenied, "{e}");
        denied(std::fs::read(own).unwrap_err());
        denied(Command::new("/usr/bin/true").status().unwrap_err());
        std::fs::read("/etc/hostname").unwrap();
        // The debug log is written and rotated in its folder.
        std::fs::write(log.join("amsel.log"), b"x").unwrap();
        std::fs::rename(log.join("amsel.log"), log.join("amsel.log.1")).unwrap();
        std::fs::write(&file, b"[call]\n").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"[call]\n");
        denied(std::fs::read(&beside).unwrap_err());
        denied(std::fs::write(&beside, b"y").unwrap_err());
        denied(std::fs::write(settings.join("new"), b"y").unwrap_err());
        denied(std::fs::remove_file(&file).unwrap_err());
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.send_to(b"x", socket.local_addr().unwrap()).unwrap();
        if level == "full" {
            denied(TcpStream::connect("127.0.0.1:9").unwrap_err());
        }
        denied(UnixStream::connect(&path).unwrap_err());
        for (family, protocol) in [
            (libc::AF_INET, libc::IPPROTO_MPTCP),
            (libc::AF_INET6, libc::IPPROTO_MPTCP),
            (libc::AF_INET, IPPROTO_SMC),
            (AF_SMC, 0),
        ] {
            // SAFETY: only asks for a socket.
            let made = unsafe { libc::socket(family, libc::SOCK_STREAM, protocol) };
            assert_eq!(made, -1, "{family} {protocol}");
            denied(std::io::Error::last_os_error());
        }
        #[cfg(target_arch = "x86_64")]
        {
            // SAFETY: execve with null pointers, which fails without the filter as well.
            let result = unsafe { libc::syscall(X32 | 520, 0, 0, 0) };
            assert_eq!(result, -1);
            assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(libc::EPERM));
        }
    }
}
