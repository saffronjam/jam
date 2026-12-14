import AppKit
import Carbon
import CoreGraphics
import Foundation

// Ordinary committed text travels through WindowServer keyboard events. IME
// composition uses physical-keys.swift instead of setting a Unicode payload.
// https://developer.apple.com/documentation/coregraphics/cgevent/keyboardsetunicodestring(stringlength:unicodestring:)
let bundle = URL(fileURLWithPath: CommandLine.arguments[1]).resolvingSymlinksInPath()
let pid = Int32(CommandLine.arguments[2])!
let text = CommandLine.arguments[3]
guard
  let app = NSWorkspace.shared.runningApplications.first(where: { $0.processIdentifier == pid }),
  app.bundleURL?.resolvingSymlinksInPath().path == bundle.path
else { fatalError("Unicode keyboard input requires the same owned application") }

func requireForeground() {
  // AppKit can briefly report no foreground process during a window
  // transition. Post nothing until the original application owns focus.
  let deadline = Date().addingTimeInterval(2)
  while !app.isTerminated {
    if NSWorkspace.shared.frontmostApplication?.processIdentifier == pid && app.isActive { return }
    guard Date() < deadline else { break }
    RunLoop.current.run(until: Date().addingTimeInterval(0.01))
  }
  fatalError("The owned application lost foreground focus during Unicode input")
}
requireForeground()
precondition(
  CGPreflightPostEventAccess(), "Native Unicode keyboard input needs event-posting permission")
func selectedSource() -> String {
  let source = TISCopyCurrentKeyboardInputSource().takeRetainedValue()
  let pointer = TISGetInputSourceProperty(source, kTISPropertyInputSourceID)!
  return Unmanaged<CFString>.fromOpaque(pointer).takeUnretainedValue() as String
}
let originalSource = selectedSource()
guard let source = CGEventSource(stateID: .privateState) else {
  fatalError("Cannot create the native Unicode keyboard event source")
}
var count = 0
func post(_ units: [UInt16]) {
  for down in [true, false] {
    requireForeground()
    precondition(selectedSource() == originalSource, "Unicode input changed the native source")
    guard let event = CGEvent(keyboardEventSource: source, virtualKey: 0, keyDown: down) else {
      fatalError("Cannot create a native Unicode keyboard event")
    }
    event.flags = []
    units.withUnsafeBufferPointer {
      event.keyboardSetUnicodeString(stringLength: $0.count, unicodeString: $0.baseAddress)
    }
    event.post(tap: .cghidEventTap)
    count += 1
    // Repeated Unicode events use the same virtual key. Let the input server
    // release that key before the next event.
    RunLoop.current.run(until: Date().addingTimeInterval(0.005))
  }
}
// Setup commands are committed text. AppKit accepts a short string in a
// single key event. Keep each scalar intact and raw typing one key at a time.
let shellCommand = CommandLine.arguments.dropFirst(4).first == "--shell-command"
var pending = [UInt16]()
for scalar in text.unicodeScalars {
  let units = String(scalar).utf16
  if !pending.isEmpty && (!shellCommand || pending.count + units.count > 16) {
    post(pending)
    pending.removeAll(keepingCapacity: true)
  }
  pending.append(contentsOf: units)
}
if !pending.isEmpty { post(pending) }
precondition(selectedSource() == originalSource, "Unicode input changed the native source")
FileHandle.standardOutput.write(
  try JSONSerialization.data(withJSONObject: [
    "pid": pid, "source": originalSource, "text": text,
    "key_events": count, "backend": "CGEvent Unicode key down/up",
  ]))
