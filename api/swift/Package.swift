// swift-tools-version:5.10
// The package the Swift check builds: api/swift.sh copies it to
// api/.build/swift next to the prepared openapi.json, and the generator
// plugin writes the client during `swift build`. Nothing here ships.
import PackageDescription

let package = Package(
    name: "UnaAPI",
    platforms: [.macOS(.v13), .iOS(.v16)],
    products: [.library(name: "UnaAPI", targets: ["UnaAPI"])],
    dependencies: [
        .package(url: "https://github.com/apple/swift-openapi-generator", exact: "1.14.4"),
        .package(url: "https://github.com/apple/swift-openapi-runtime", exact: "1.13.4"),
    ],
    targets: [
        .target(
            name: "UnaAPI",
            dependencies: [.product(name: "OpenAPIRuntime", package: "swift-openapi-runtime")],
            plugins: [.plugin(name: "OpenAPIGenerator", package: "swift-openapi-generator")]
        )
    ]
)
