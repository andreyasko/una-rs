// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "UnaRS",
    platforms: [
        .iOS(.v17),
        .macOS(.v14),
    ],
    products: [
        .library(name: "UnaCore", targets: ["UnaCore"]),
        .library(name: "UnaUI", targets: ["UnaUI"]),
    ],
    targets: [
        .target(
            name: "UnaCore",
            path: "Sources/UnaCore"
        ),
        .target(
            name: "UnaUI",
            dependencies: ["UnaCore"],
            path: "Sources/UnaUI"
        ),
        .testTarget(
            name: "UnaCoreTests",
            dependencies: ["UnaCore"],
            path: "Tests/UnaCoreTests"
        ),
    ]
)
