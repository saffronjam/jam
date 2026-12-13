import Carbon
import Foundation

// Read the actual keycodes for this layout, preferring unmodified keys.
let source = TISCopyCurrentKeyboardLayoutInputSource().takeRetainedValue()
guard let pointer = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData) else {
  fatalError("The native keyboard layout has no physical translation table")
}
let data = Unmanaged<CFData>.fromOpaque(pointer).takeUnretainedValue()
let layout = UnsafeRawPointer(CFDataGetBytePtr(data)!).assumingMemoryBound(to: UCKeyboardLayout.self)
func translated(_ key: UInt16, _ flags: Int) -> String {
  var state: UInt32 = 0
  var count = 0
  var characters = [UniChar](repeating: 0, count: 8)
  let result = UCKeyTranslate(
    layout, key, UInt16(kUCKeyActionDown), UInt32(flags >> 8), UInt32(LMGetKbdType()),
    OptionBits(kUCKeyTranslateNoDeadKeysMask), &state, characters.count, &count, &characters)
  guard result == noErr else { return "" }
  return String(utf16CodeUnits: characters, count: Int(count))
}
func printable(_ text: String) -> Bool {
  text.unicodeScalars.count == 1 && (32...126).contains(Int(text.unicodeScalars.first!.value))
}
var keys: [String: [String: Any]] = [:]
for flags in [0, shiftKey, optionKey, optionKey | shiftKey] {
  for code in UInt16(0)..<UInt16(128) {
    let text = translated(code, flags)
    guard printable(text), keys[text] == nil else { continue }
    keys[text] = [
      "key_code": code, "shift": flags & shiftKey != 0, "option": flags & optionKey != 0,
    ]
  }
}
FileHandle.standardOutput.write(try JSONSerialization.data(withJSONObject: keys, options: [.sortedKeys]))
