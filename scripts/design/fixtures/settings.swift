import Foundation

struct WorkspaceSettings {
    let name: String
    let refreshSeconds: Int
}

let defaults = WorkspaceSettings(
    name: "Development",
    refreshSeconds: 30
)
