import Foundation
import Vision

// The image is cropped to the single visible window of the owned accessory PID.
// Read its rendered label without requiring a second process to have AX access.
let image = URL(fileURLWithPath: CommandLine.arguments[1])
let label = CommandLine.arguments[2]
let request = VNRecognizeTextRequest()
request.recognitionLevel = .accurate
request.usesLanguageCorrection = false
try VNImageRequestHandler(url: image).perform([request])
let matches = (request.results ?? []).compactMap { observation -> [String: CGFloat]? in
  guard observation.topCandidates(1).first?.string == label else { return nil }
  let box = observation.boundingBox
  // Vision uses a lower-left origin. Desktop pointer input uses an upper-left origin.
  return ["x": box.minX, "y": 1 - box.maxY, "width": box.width, "height": box.height]
}
FileHandle.standardOutput.write(try JSONEncoder().encode(matches))
