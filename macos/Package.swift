// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "HojaApp",
    platforms: [.macOS(.v14)],
    products: [
        .executable(name: "HojaApp", targets: ["HojaApp"])
    ],
    targets: [
        .executableTarget(
            name: "HojaApp",
            path: "Sources/HojaApp",
            swiftSettings: [
                .swiftLanguageMode(.v5)
            ]
        )
    ]
)
