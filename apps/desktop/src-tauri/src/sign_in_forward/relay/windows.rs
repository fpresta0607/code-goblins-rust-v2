use std::{
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    os::windows::io::AsRawSocket,
    path::PathBuf,
    time::Duration,
};
use tokio::net::{TcpSocket, TcpStream};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER, NO_ERROR},
    NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP_STATE_LISTEN, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID,
        TCP_TABLE_OWNER_PID_ALL,
    },
    Networking::WinSock::{
        AF_INET, AF_INET6, SO_EXCLUSIVEADDRUSE, SOL_SOCKET, WSAGetLastError, setsockopt,
    },
    System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    },
};

pub(super) fn exclusive(socket: &TcpSocket) -> io::Result<()> {
    let value = 1i32.to_ne_bytes();
    let result = unsafe {
        setsockopt(
            socket.as_raw_socket() as usize,
            SOL_SOCKET,
            SO_EXCLUSIVEADDRUSE,
            value.as_ptr(),
            value.len() as i32,
        )
    };
    if result != 0 {
        return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
    }
    Ok(())
}

fn is_wsl_relay(pid: u32) -> bool {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return false;
    }
    let mut path = [0; 1024];
    let mut size = path.len() as u32;
    let result = unsafe { QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut size) };
    unsafe {
        CloseHandle(process);
    }
    if result == 0 {
        return false;
    }
    let image = String::from_utf16_lossy(&path[..size as usize]);
    std::env::var_os("ProgramFiles").is_some_and(|base| {
        image.eq_ignore_ascii_case(
            &PathBuf::from(base)
                .join(r"WSL\wslrelay.exe")
                .to_string_lossy(),
        )
    })
}

pub(super) async fn wait_for_listener(address: SocketAddr) -> io::Result<()> {
    let mut delay = Duration::from_millis(10);
    while !published(address, None)? {
        tokio::time::sleep_until(tokio::time::Instant::now() + delay).await;
        delay = (delay * 2).min(Duration::from_millis(400));
    }
    Ok(())
}

pub(super) fn verify_peer(stream: &TcpStream) -> io::Result<()> {
    if !published(stream.peer_addr()?, Some(stream.local_addr()?.port()))? {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

fn published(address: SocketAddr, local: Option<u16>) -> io::Result<bool> {
    let (family, stride) = if address.is_ipv4() {
        (AF_INET, size_of::<MIB_TCPROW_OWNER_PID>())
    } else {
        (AF_INET6, size_of::<MIB_TCP6ROW_OWNER_PID>())
    };
    let mut size = 0;
    let read = |table, size| unsafe {
        GetExtendedTcpTable(table, size, 0, family.into(), TCP_TABLE_OWNER_PID_ALL, 0)
    };
    if read(std::ptr::null_mut(), &mut size) != ERROR_INSUFFICIENT_BUFFER || size < 4 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut table = vec![0u32; (size as usize).div_ceil(4) + 1024];
    size = (table.len() * 4) as u32;
    if read(table.as_mut_ptr().cast(), &mut size) != NO_ERROR {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let count = table[0] as usize;
    if count > (size as usize).saturating_sub(4) / stride {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut listening = false;
    for row in table[1..]
        .chunks_exact(stride / size_of::<u32>())
        .take(count)
    {
        let (ip, port, remote, state, pid) = if address.is_ipv4() {
            let entry = unsafe { row.as_ptr().cast::<MIB_TCPROW_OWNER_PID>().read_unaligned() };
            (
                IpAddr::V4(Ipv4Addr::from(entry.dwLocalAddr.to_ne_bytes())),
                entry.dwLocalPort,
                entry.dwRemotePort,
                entry.dwState,
                entry.dwOwningPid,
            )
        } else {
            let entry = unsafe {
                row.as_ptr()
                    .cast::<MIB_TCP6ROW_OWNER_PID>()
                    .read_unaligned()
            };
            (
                IpAddr::V6(Ipv6Addr::from(entry.ucLocalAddr)),
                entry.dwLocalPort,
                entry.dwRemotePort,
                entry.dwState,
                entry.dwOwningPid,
            )
        };
        if u16::from_be(port as u16) != address.port()
            || (!ip.is_unspecified() && ip != address.ip())
        {
            continue;
        }
        let is_listener = state == MIB_TCP_STATE_LISTEN as u32;
        if !is_listener && Some(u16::from_be(remote as u16)) != local {
            continue;
        }
        if ip.is_unspecified() || !is_wsl_relay(pid) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        listening |= is_listener;
    }
    Ok(listening)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[tokio::test]
    async fn unrelated_listeners_are_refused_without_receiving_a_connection() {
        for ip in [
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
        ] {
            let listener = TcpListener::bind((ip, 0)).unwrap();
            listener.set_nonblocking(true).unwrap();
            let address = listener.local_addr().unwrap();
            assert_eq!(
                published(address, None).unwrap_err().kind(),
                io::ErrorKind::PermissionDenied
            );
            assert_eq!(
                listener.accept().unwrap_err().kind(),
                io::ErrorKind::WouldBlock
            );
            let client = TcpStream::connect(listener.local_addr().unwrap())
                .await
                .unwrap();
            assert_eq!(
                verify_peer(&client).unwrap_err().kind(),
                io::ErrorKind::PermissionDenied
            );
            drop(client);
            drop(listener);
            assert!(!published(address, None).unwrap());
        }
    }

    #[tokio::test]
    async fn exclusive_binding_cannot_be_reused_during_the_lease() {
        for ip in [
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
        ] {
            let socket = || {
                if ip.is_ipv4() {
                    TcpSocket::new_v4().unwrap()
                } else {
                    TcpSocket::new_v6().unwrap()
                }
            };
            let second = socket();
            let socket = socket();
            exclusive(&socket).unwrap();
            socket.bind((ip, 0).into()).unwrap();
            let address = socket.local_addr().unwrap();
            let listener = socket.listen(1).unwrap();
            second.set_reuseaddr(true).unwrap();
            assert!(second.bind(address).is_err());
            drop(listener);
            assert!(TcpListener::bind(address).is_ok());
        }
    }
}
