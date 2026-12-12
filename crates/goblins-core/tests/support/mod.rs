use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

pub fn write_executable(path: &Path, contents: impl AsRef<[u8]>, mode: &str) {
    let mut writer = Command::new("/bin/sh")
        .args(["-c", "cat > \"$0\" && chmod \"$1\" \"$0\""])
        .arg(path)
        .arg(mode)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    writer
        .stdin
        .take()
        .unwrap()
        .write_all(contents.as_ref())
        .unwrap();
    assert!(writer.wait().unwrap().success());
}
