import Foundation

extension Store {
  func refreshGitSummaries() {
    guard ready, canReadGitSummary, !gitSummaryLoading,
      Date().timeIntervalSince(gitSummaryTime) > 3
    else { return }
    gitSummaryLoading = true
    gitSummaryTime = Date()
    let observed = Dictionary(
      uniqueKeysWithValues: workspaces.compactMap { workspace in
        workspace.summaryPath.map { (workspace.id, $0) }
      })
    let paths = Dictionary(grouping: observed) { item in
      WorkspaceSelection.endpoint(of: item.key) + ":" + item.value
    }
    DispatchQueue.global(qos: .utility).async {
      var summaries: [String: GitSummary] = [:]
      for group in paths.values {
        guard let id = group.first?.key,
          let values = rpc(["GitSummary": ["workspace": id]])["GitSummary"]
            as? [String: Any],
          let added = values["added"] as? Int, let removed = values["removed"] as? Int
        else { continue }
        let review = (values["review"] as? [String: Any]).flatMap { value -> ReviewRequest? in
          guard let data = try? JSONSerialization.data(withJSONObject: value) else { return nil }
          return try? JSONDecoder().decode(ReviewRequest.self, from: data)
        }
        for (id, _) in group {
          summaries[id] = GitSummary(added: added, removed: removed, review: review)
        }
      }
      let result = summaries
      DispatchQueue.main.async {
        self.gitSummaryLoading = false
        let valid = result.filter { id, _ in
          self.workspaces.first(where: { $0.id == id }).map {
            $0.summaryPath == observed[id]
          } ?? false
        }
        if self.gitSummaries != valid { self.gitSummaries = valid }
      }
    }
  }
}
