//! Decides whether a WebUI is served by a Resilio Sync on this machine, so
//! the paths it shows are paths on this file system.
//!
//! A local address is not enough: an SSH tunnel, a container's published port
//! or a socat forward also listen locally but lead elsewhere. So this also
//! finds the process that owns the listening socket, through `/proc`, and
//! requires it to be `rslsync`.

use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::unix::fs::MetadataExt;

use url::{Host, Url};

/// Every Linux build, including the Debian, Arch and Nix packages, runs under
/// this name.
const RESILIO: &str = "rslsync";

#[derive(Debug, PartialEq, Eq)]
struct Listener {
    address: IpAddr,
    uid: u32,
    inode: u64,
}

/// `Err` says why not.
pub fn served_locally(url: &str) -> Result<(), String> {
    let url = Url::parse(url).map_err(|e| e.to_string())?;
    let host = url.host().ok_or("the URL has no host")?;
    let targets = local_addresses(&host).ok_or_else(|| format!("{host} is not this machine"))?;
    let port = url.port_or_known_default().ok_or("the URL has no port")?;

    let mut why = format!("nothing on this machine listens on port {port}");
    let own_uid = fs::metadata("/proc/self").map_err(|e| e.to_string())?.uid();
    for listener in listeners(port) {
        if !serves(&listener.address, &targets) {
            continue;
        }
        let pids = pids_of(listener.uid);
        if let Some(pid) = socket_owner(listener.inode, &pids) {
            let name = process_name(pid);
            if name == RESILIO {
                return Ok(());
            }
            why = format!("port {port} is served by {name} (pid {pid}), not Resilio Sync");
        } else if listener.uid != own_uid {
            // Another user's descriptors are unreadable, so accept a socket of
            // a user who runs rslsync (a system-wide service, say). Our own
            // are always readable, so one of ours not found is not trusted.
            if pids.iter().any(|&pid| process_name(pid) == RESILIO) {
                return Ok(());
            }
            why = format!(
                "port {port} belongs to uid {}, which runs no {RESILIO}",
                listener.uid
            );
        } else {
            why = format!("could not find the process listening on port {port}");
        }
    }
    Err(why)
}

/// The local addresses a host stands for; `None` if it is another machine.
/// Names other than this machine's own are not looked up: that would block,
/// and a name that leads here may not on the next network.
fn local_addresses(host: &Host<&str>) -> Option<Vec<IpAddr>> {
    let loopback = || vec![Ipv4Addr::LOCALHOST.into(), Ipv6Addr::LOCALHOST.into()];
    let interfaces = || -> Vec<IpAddr> {
        let found = if_addrs::get_if_addrs().unwrap_or_default();
        found.iter().map(if_addrs::Interface::ip).collect()
    };
    let address: IpAddr = match host {
        Host::Ipv4(ip) => (*ip).into(),
        Host::Ipv6(ip) => (*ip).into(),
        Host::Domain(name) => {
            let name = name.to_ascii_lowercase();
            if name == "localhost" || name.ends_with(".localhost") {
                return Some(loopback());
            }
            let own = fs::read_to_string("/proc/sys/kernel/hostname").ok()?;
            return (name == own.trim().to_ascii_lowercase()).then(interfaces);
        }
    };
    if address.is_unspecified() {
        Some(loopback())
    } else if address.is_loopback() || interfaces().contains(&address) {
        Some(vec![address])
    } else {
        None
    }
}

fn serves(listener: &IpAddr, targets: &[IpAddr]) -> bool {
    match listener {
        IpAddr::V4(ip) if ip.is_unspecified() => targets.iter().any(IpAddr::is_ipv4),
        // Also takes IPv4 unless bindv6only.
        IpAddr::V6(ip) if ip.is_unspecified() => true,
        _ => targets
            .iter()
            .any(|t| t.to_canonical() == listener.to_canonical()),
    }
}

fn listeners(port: u16) -> Vec<Listener> {
    ["/proc/net/tcp", "/proc/net/tcp6"]
        .iter()
        .filter_map(|table| fs::read_to_string(table).ok())
        .flat_map(|table| parse_listeners(&table, port))
        .collect()
}

fn parse_listeners(table: &str, port: u16) -> Vec<Listener> {
    table
        .lines()
        .skip(1)
        .filter_map(|line| {
            // sl local remote state tx:rx tr:when retransmits uid timeout inode
            let columns: Vec<_> = line.split_whitespace().collect();
            let (address, its_port) = columns.get(1)?.split_once(':')?;
            let listening = *columns.get(3)? == "0A";
            if !listening || u16::from_str_radix(its_port, 16) != Ok(port) {
                return None;
            }
            Some(Listener {
                address: parse_address(address)?,
                uid: columns.get(7)?.parse().ok()?,
                inode: columns.get(9)?.parse().ok().filter(|&inode| inode != 0)?,
            })
        })
        .collect()
}

/// `/proc/net/tcp` prints each 32-bit word of an address in host byte order:
/// "0100007F" is 127.0.0.1 on a little-endian machine.
fn parse_address(hex: &str) -> Option<IpAddr> {
    if !hex.is_ascii() || !matches!(hex.len(), 8 | 32) {
        return None;
    }
    let mut bytes = Vec::with_capacity(16);
    for at in (0..hex.len()).step_by(8) {
        let word = u32::from_str_radix(&hex[at..at + 8], 16).ok()?;
        bytes.extend(word.to_ne_bytes());
    }
    <[u8; 4]>::try_from(bytes.as_slice())
        .map(IpAddr::from)
        .or_else(|_| <[u8; 16]>::try_from(bytes.as_slice()).map(IpAddr::from))
        .ok()
}

fn pids_of(uid: u32) -> Vec<u32> {
    let entries = fs::read_dir("/proc").into_iter().flatten().flatten();
    entries
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .filter(|pid| real_uid(*pid) == Some(uid))
        .collect()
}

fn real_uid(pid: u32) -> Option<u32> {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let line = status.lines().find_map(|line| line.strip_prefix("Uid:"))?;
    line.split_whitespace().next()?.parse().ok()
}

fn socket_owner(inode: u64, pids: &[u32]) -> Option<u32> {
    let target = format!("socket:[{inode}]");
    pids.iter().copied().find(|pid| {
        let fds = fs::read_dir(format!("/proc/{pid}/fd"));
        fds.into_iter()
            .flatten()
            .flatten()
            .any(|fd| fs::read_link(fd.path()).is_ok_and(|link| link.as_os_str() == &*target))
    })
}

fn process_name(pid: u32) -> String {
    fs::read_to_string(format!("/proc/{pid}/comm"))
        .map(|name| name.trim().to_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn proc_table() {
        let table = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
            \x20  0: 0100007F:22B8 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 4242 1\n\
            \x20  1: 0100007F:22B8 0100007F:C000 01 00000000:00000000 00:00000000 00000000  1000        0 4243 1\n";
        if cfg!(target_endian = "little") {
            let expected = Listener {
                address: Ipv4Addr::LOCALHOST.into(),
                uid: 1000,
                inode: 4242,
            };
            assert_eq!(parse_listeners(table, 8888), [expected]);
        }
        assert_eq!(parse_listeners(table, 80), []);
        assert_eq!(
            parse_address(&"0".repeat(32)),
            Some(Ipv6Addr::UNSPECIFIED.into())
        );
        assert_eq!(parse_address("xyz"), None);
    }

    #[test]
    fn a_listener_of_ours_that_is_not_resilio() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let why = served_locally(&format!("http://localhost:{port}/gui/")).unwrap_err();
        assert!(why.contains("not Resilio Sync"), "{why}");
    }

    #[test]
    fn other_machines() {
        for url in ["http://192.0.2.1:8888/", "https://example.org/", "nonsense"] {
            assert!(served_locally(url).is_err(), "{url}");
        }
        let v6_any = IpAddr::from(Ipv6Addr::UNSPECIFIED);
        let v4_any = IpAddr::from(Ipv4Addr::UNSPECIFIED);
        assert!(serves(&v6_any, &[Ipv4Addr::LOCALHOST.into()]));
        assert!(!serves(&v4_any, &[Ipv6Addr::LOCALHOST.into()]));
        assert!(serves(
            &"::ffff:127.0.0.1".parse().unwrap(),
            &[Ipv4Addr::LOCALHOST.into()]
        ));
    }
}
