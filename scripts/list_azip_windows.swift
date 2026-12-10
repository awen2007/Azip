import Cocoa

let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
guard let windows = CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]] else {
    exit(1)
}
for window in windows {
    let owner = window[kCGWindowOwnerName as String] as? String ?? ""
    if owner == "AZip" {
        let number = window[kCGWindowNumber as String] as? Int ?? 0
        let bounds = window[kCGWindowBounds as String] as? [String: Any] ?? [:]
        print("\(number) \(bounds)")
    }
}
