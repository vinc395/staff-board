// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "StaffBoard",
    // (Built with xtool, SwiftUI needs a part of iOS that came with version 18: on an older one the app
    // would close at once.)
    platforms: [.iOS(.v18)],
    products: [
        // xtool makes the app from this library product (see xtool.yml).
        .library(name: "StaffBoard", targets: ["StaffBoard"])
    ],
    targets: [
        // (-S: no paths of the computer it was built on in the app.)
        .target(name: "StaffBoard", linkerSettings: [.unsafeFlags(["-Xlinker", "-S"], .when(configuration: .release))])
    ],
    swiftLanguageModes: [.v5]
)
