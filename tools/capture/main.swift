// mesaviva-capture: turn a folder of phone photos of a dish into a 3D model, on this Mac,
// with Apple's built-in Object Capture (RealityKit PhotogrammetrySession). Free and offline.
//
//   mesaviva-capture <photos-folder> <output.usdz> [preview|reduced|medium|full]
//
// Tips for staff: 30-60 photos, walk around the plate twice (low and high angle), even light,
// plate filling most of the frame, no moving hands or steam.

import Foundation
import RealityKit

let args = CommandLine.arguments
guard args.count >= 3 else {
    print("usage: mesaviva-capture <photos-folder> <output.usdz> [preview|reduced|medium|full]")
    exit(2)
}
let input = URL(fileURLWithPath: args[1], isDirectory: true)
let output = URL(fileURLWithPath: args[2])
let detail: PhotogrammetrySession.Request.Detail = {
    switch args.count > 3 ? args[3] : "reduced" {
    case "preview": return .preview
    case "medium": return .medium
    case "full": return .full
    default: return .reduced // ~25k triangles, 2K textures: made for AR on phones
    }
}()

guard PhotogrammetrySession.isSupported else {
    print("Object Capture is not supported on this Mac.")
    exit(1)
}

var config = PhotogrammetrySession.Configuration()
config.featureSensitivity = .high
config.sampleOrdering = .sequential
config.isObjectMaskingEnabled = true

let session: PhotogrammetrySession
do {
    session = try PhotogrammetrySession(input: input, configuration: config)
} catch {
    print("Could not start: \(error)")
    exit(1)
}

let started = Date()
let waiter = Task {
    do {
        for try await out in session.outputs {
            switch out {
            case .requestProgress(_, let fraction):
                print(String(format: "progress %.0f%%", fraction * 100))
            case .requestComplete(_, let result):
                if case .modelFile(let url) = result { print("model \(url.path)") }
            case .requestError(_, let error):
                print("error \(error)")
                exit(1)
            case .processingComplete:
                print(String(format: "done in %.0f s", Date().timeIntervalSince(started)))
                exit(0)
            case .invalidSample(let id, let reason):
                print("skipped photo \(id): \(reason)")
            case .skippedSample(let id):
                print("skipped photo \(id)")
            default:
                break
            }
        }
    } catch {
        print("failed: \(error)")
        exit(1)
    }
}

do {
    try session.process(requests: [.modelFile(url: output, detail: detail)])
} catch {
    print("Could not process: \(error)")
    exit(1)
}
RunLoop.main.run()
withExtendedLifetime(waiter) {}
