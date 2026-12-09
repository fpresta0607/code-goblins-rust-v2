import CoreGraphics
import Foundation

let USAGE_REFUSED: Int32 = 2
let NO_LAYER_ZERO_WINDOW: Int32 = 1
let WINDOW_WITHOUT_NAME: Int32 = 3

guard CommandLine.arguments.count == 2, let pid = pid_t(CommandLine.arguments[1]) else {
    FileHandle.standardError.write(Data("usage: macos-window <pid>\n".utf8))
    exit(USAGE_REFUSED)
}
let listed = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
let windows = listed.filter {
    $0[kCGWindowOwnerPID as String] as? pid_t == pid && $0[kCGWindowLayer as String] as? Int == 0
}
guard let first = windows.first else {
    exit(NO_LAYER_ZERO_WINDOW)
}
let named = windows.first { !(($0[kCGWindowName as String] as? String) ?? "").isEmpty }
guard let window = named, let name = window[kCGWindowName as String] as? String else {
    print(first[kCGWindowNumber as String] as? Int ?? 0)
    exit(WINDOW_WITHOUT_NAME)
}
print(window[kCGWindowNumber as String] as? Int ?? 0)
print(name)
