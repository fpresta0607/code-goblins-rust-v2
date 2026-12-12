use std::{io, net::Ipv4Addr, os::windows::io::AsRawSocket, path::PathBuf};
use tokio::net::{TcpSocket, TcpStream};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER, NO_ERROR},
    NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP_STATE_LISTEN, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_ALL,
    },
    Networking::WinSock::{AF_INET, SO_EXCLUSIVEADDRUSE, SOL_SOCKET, WSAGetLastError, setsockopt},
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

pub(super) fn verify_peer(stream: &TcpStream) -> io::Result<()> {
    let port = stream.peer_addr()?.port();
    let local = stream.local_addr()?.port();
    let mut size = 0;
    let read = |table, size| unsafe {
        GetExtendedTcpTable(table, size, 0, AF_INET.into(), TCP_TABLE_OWNER_PID_ALL, 0)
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
    if count > (size as usize).saturating_sub(4) / size_of::<MIB_TCPROW_OWNER_PID>() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let rows = unsafe {
        std::slice::from_raw_parts(table[1..].as_ptr().cast::<MIB_TCPROW_OWNER_PID>(), count)
    };
    for row in rows {
        if u16::from_be(row.dwLocalPort as u16) == port
            && (row.dwLocalAddr == 0
                || row.dwLocalAddr.to_ne_bytes() == Ipv4Addr::LOCALHOST.octets())
            && (row.dwState == MIB_TCP_STATE_LISTEN as u32
                || u16::from_be(row.dwRemotePort as u16) == local)
            && !is_wsl_relay(row.dwOwningPid)
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(())
}
