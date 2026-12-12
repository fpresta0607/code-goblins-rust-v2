const AUDIT_ARCH_X86_64: u32 = 0xc000_003e;
const X32_SYSCALL_BIT: u32 = 0x4000_0000;
const OFFSET_ARCHITECTURE: u32 = 4;
const OFFSET_SYSCALL: u32 = 0;
const LOAD_WORD: u16 = 0x20;
const JUMP_IF_EQUAL: u16 = 0x15;
const JUMP_IF_AT_LEAST: u16 = 0x35;
const RETURN: u16 = 0x06;
const ALLOW: u32 = 0x7fff_0000;
const DENY_WITH_PERMISSION_ERROR: u32 = 0x0005_0000 | 1;

const DENIED: &[(&str, u32)] = &[
    ("ptrace", 101),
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
        instruction(JUMP_IF_AT_LEAST, count + 1, 0, X32_SYSCALL_BIT),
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
        for allowed in [0, 1, 2, 9, 56, 57, 59, 202, 228, 257, 435] {
            assert_eq!(
                run(&program, AUDIT_ARCH_X86_64, allowed),
                ALLOW,
                "syscall {allowed}"
            );
        }
    }
}
