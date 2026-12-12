const AUDIT_ARCH_X86_64: u32 = 0xc000_003e;
const X32_SYSCALL_BIT: u32 = 0x4000_0000;
const OFFSET_ARCHITECTURE: u32 = 4;
const OFFSET_SYSCALL: u32 = 0;
const OFFSET_FIRST_ARGUMENT: u32 = 16;
const OFFSET_SECOND_ARGUMENT: u32 = OFFSET_FIRST_ARGUMENT + 8;
const OFFSET_THIRD_ARGUMENT: u32 = OFFSET_SECOND_ARGUMENT + 8;
const BITWISE_AND: u16 = 0x54;
const CLONE_NEWTIME: i32 = 0x80;
const NAMESPACE_FLAGS: u32 = (CLONE_NEWTIME
    | libc::CLONE_NEWNS
    | libc::CLONE_NEWCGROUP
    | libc::CLONE_NEWUTS
    | libc::CLONE_NEWIPC
    | libc::CLONE_NEWUSER
    | libc::CLONE_NEWPID
    | libc::CLONE_NEWNET) as u32;
const SOCKET: u32 = 41;
const SOCKETPAIR: u32 = 53;
const CLONE: u32 = 56;
const CLONE3: u32 = 435;
const JUMP_IF_BITS_SET: u16 = 0x45;
const LOAD_WORD: u16 = 0x20;
const JUMP_IF_EQUAL: u16 = 0x15;
const JUMP_IF_AT_LEAST: u16 = 0x35;
const RETURN: u16 = 0x06;
const ALLOW: u32 = 0x7fff_0000;
const DENY_WITH_PERMISSION_ERROR: u32 = 0x0005_0000 | 1;

const DENIED: &[(&str, u32)] = &[
    ("io_uring_setup", 425),
    ("io_uring_enter", 426),
    ("io_uring_register", 427),
    ("userfaultfd", 323),
    ("ptrace", 101),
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
    ("process_vm_readv", 310),
    ("process_vm_writev", 311),
    ("add_key", 248),
    ("request_key", 249),
    ("keyctl", 250),
    ("bpf", 321),
    ("perf_event_open", 298),
    ("mount", 165),
    ("umount2", 166),
    ("pivot_root", 155),
    ("chroot", 161),
    ("unshare", 272),
    ("setns", 308),
    ("kexec_load", 246),
    ("kexec_file_load", 320),
    ("init_module", 175),
    ("finit_module", 313),
    ("delete_module", 176),
    ("reboot", 169),
    ("swapon", 167),
    ("swapoff", 168),
    ("open_by_handle_at", 304),
    ("open_tree", 428),
    ("move_mount", 429),
    ("fsopen", 430),
    ("fsconfig", 431),
    ("fsmount", 432),
    ("fspick", 433),
    ("mount_setattr", 442),
];

fn instruction(code: u16, jump_if_true: u8, jump_if_false: u8, argument: u32) -> [u8; 8] {
    let mut bytes = [0; 8];
    bytes[..2].copy_from_slice(&code.to_ne_bytes());
    bytes[2] = jump_if_true;
    bytes[3] = jump_if_false;
    bytes[4..].copy_from_slice(&argument.to_ne_bytes());
    bytes
}

pub(super) fn program() -> Vec<u8> {
    let count = u8::try_from(DENIED.len()).expect("a short deny list");
    let mut program = vec![
        instruction(LOAD_WORD, 0, 0, OFFSET_ARCHITECTURE),
        instruction(JUMP_IF_EQUAL, 1, 0, AUDIT_ARCH_X86_64),
        instruction(RETURN, 0, 0, DENY_WITH_PERMISSION_ERROR),
        instruction(LOAD_WORD, 0, 0, OFFSET_SYSCALL),
        instruction(JUMP_IF_AT_LEAST, 0, 1, X32_SYSCALL_BIT),
        instruction(RETURN, 0, 0, DENY_WITH_PERMISSION_ERROR),
        instruction(JUMP_IF_EQUAL, 0, 1, CLONE3),
        instruction(RETURN, 0, 0, 0x0005_0000 | libc::ENOSYS as u32),
        instruction(JUMP_IF_EQUAL, 0, 4, CLONE),
        instruction(LOAD_WORD, 0, 0, OFFSET_FIRST_ARGUMENT),
        instruction(JUMP_IF_BITS_SET, 0, 1, NAMESPACE_FLAGS),
        instruction(RETURN, 0, 0, DENY_WITH_PERMISSION_ERROR),
        instruction(RETURN, 0, 0, ALLOW),
        instruction(JUMP_IF_EQUAL, 1, 0, SOCKET),
        instruction(JUMP_IF_EQUAL, 0, 15, SOCKETPAIR),
        instruction(LOAD_WORD, 0, 0, OFFSET_FIRST_ARGUMENT),
        instruction(JUMP_IF_EQUAL, 12, 0, libc::AF_UNIX as u32),
        instruction(JUMP_IF_EQUAL, 2, 0, libc::AF_INET as u32),
        instruction(JUMP_IF_EQUAL, 1, 0, libc::AF_INET6 as u32),
        instruction(RETURN, 0, 0, 0x0005_0000 | libc::EAFNOSUPPORT as u32),
        instruction(LOAD_WORD, 0, 0, OFFSET_SECOND_ARGUMENT),
        instruction(
            BITWISE_AND,
            0,
            0,
            !(libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK) as u32,
        ),
        instruction(JUMP_IF_EQUAL, 1, 0, libc::SOCK_STREAM as u32),
        instruction(JUMP_IF_EQUAL, 0, 4, libc::SOCK_DGRAM as u32),
        instruction(LOAD_WORD, 0, 0, OFFSET_THIRD_ARGUMENT),
        instruction(JUMP_IF_EQUAL, 3, 0, 0),
        instruction(JUMP_IF_EQUAL, 2, 0, libc::IPPROTO_TCP as u32),
        instruction(JUMP_IF_EQUAL, 1, 0, libc::IPPROTO_UDP as u32),
        instruction(RETURN, 0, 0, 0x0005_0000 | libc::EPROTONOSUPPORT as u32),
        instruction(RETURN, 0, 0, ALLOW),
    ];
    for (index, (_, number)) in DENIED.iter().enumerate() {
        let remaining = count - u8::try_from(index).expect("a short deny list");
        program.push(instruction(JUMP_IF_EQUAL, remaining, 0, *number));
    }
    program.push(instruction(RETURN, 0, 0, ALLOW));
    program.push(instruction(RETURN, 0, 0, DENY_WITH_PERMISSION_ERROR));
    program.concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(program: &[u8], architecture: u32, syscall: u32) -> u32 {
        let words: Vec<[u8; 8]> = program
            .chunks(8)
            .map(|chunk| chunk.try_into().unwrap())
            .collect();
        let mut accumulator = 0;
        let mut counter = 0;
        loop {
            let [code0, code1, true_jump, false_jump, k0, k1, k2, k3] = words[counter];
            let code = u16::from_ne_bytes([code0, code1]);
            let argument = u32::from_ne_bytes([k0, k1, k2, k3]);
            counter += 1;
            match code {
                LOAD_WORD => {
                    accumulator = if argument == OFFSET_ARCHITECTURE {
                        architecture
                    } else if argument == OFFSET_FIRST_ARGUMENT {
                        0
                    } else {
                        syscall
                    };
                }
                JUMP_IF_EQUAL => {
                    counter += usize::from(if accumulator == argument {
                        true_jump
                    } else {
                        false_jump
                    });
                }
                JUMP_IF_BITS_SET => {
                    counter += usize::from(if accumulator & argument != 0 {
                        true_jump
                    } else {
                        false_jump
                    });
                }
                JUMP_IF_AT_LEAST => {
                    counter += usize::from(if accumulator >= argument {
                        true_jump
                    } else {
                        false_jump
                    });
                }
                RETURN => return argument,
                other => panic!("unknown instruction {other:#x}"),
            }
        }
    }

    #[test]
    fn the_filter_denies_listed_syscalls_foreign_architectures_and_x32() {
        let program = program();

        for (name, number) in DENIED {
            assert_eq!(
                run(&program, AUDIT_ARCH_X86_64, *number),
                DENY_WITH_PERMISSION_ERROR,
                "{name}"
            );
        }
        assert_eq!(
            run(&program, AUDIT_ARCH_X86_64, X32_SYSCALL_BIT | 1),
            DENY_WITH_PERMISSION_ERROR
        );
        assert_eq!(run(&program, 0xc000_00b7, 1), DENY_WITH_PERMISSION_ERROR);
        for allowed in [0, 1, 2, 9, 56, 57, 59, 202, 228, 257] {
            assert_eq!(
                run(&program, AUDIT_ARCH_X86_64, allowed),
                ALLOW,
                "syscall {allowed}"
            );
        }
    }
}
