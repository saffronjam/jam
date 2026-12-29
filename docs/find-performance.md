# Find in the focused pane

The Find shortcut toggles a bar in the focused terminal or preview. Opening a drawer leaves the terminal shortcut alone until the preview takes focus. Each terminal searches its own retained history. Each preview searches its own document.

Terminal search coalesces input for 40 ms on macOS and 70 ms on Linux. The main thread queues requests and polls small summaries. Each pane has a background search worker and a one-slot pending queue. New queries cancel superseded scans. Closing the bar cancels its search and removes the highlights.

The mirror snapshots its terminal on its own worker, then the search worker decodes and scans every retained row. Unicode grapheme-to-cell mappings preserve match positions across soft wraps and wide characters. Query matching is case-insensitive and literal. The first result and next/previous navigation scroll the focused pane’s history into view. Live output is coalesced into refreshes. Search does not send terminal input.

On the development Apple M4, a debug-build scan of 9,051 retained rows found 9,050 matches in 191 ms. Cancelling partway through the scan took 1.3 ms in that run. These are component timings, not end-to-end UI guarantees. The regression tests also cover normal and wide Unicode, soft wraps, cancellation, superseded queries, history navigation, and absence of PTY input.
