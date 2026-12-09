// Prints the number of a pid's on-screen layer 0 window on one line and its
// name on the next. Exits 1 when the pid has no such window and 3, after the
// number, when no such window has a name, as the window list leaves names out
// for a caller without screen recording permission.
import CoreGraphics
import Foundation

guard CommandLine.arguments.count == 2, let pid = pid_t(CommandLine.arguments[1]) else {
    FileHandle.standardError.write(Data("usage: macos-window <pid>\n".utf8))
    exit(2)
}
let listed = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
let windows = listed.filter {
    $0[kCGWindowOwnerPID as String] as? pid_t == pid && $0[kCGWindowLayer as String] as? Int == 0
}
guard let first = windows.first else {
    exit(1)
}
let named = windows.first { !(($0[kCGWindowName as String] as? String) ?? "").isEmpty }
guard let window = named, let name = window[kCGWindowName as String] as? String else {
    print(first[kCGWindowNumber as String] as? Int ?? 0)
    exit(3)
}
print(window[kCGWindowNumber as String] as? Int ?? 0)
print(name)
