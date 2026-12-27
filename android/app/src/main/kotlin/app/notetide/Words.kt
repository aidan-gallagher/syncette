package app.notetide

/** One line that says how things are. */
fun headline(status: Status, now: Long): String = when {
	status.folder == null -> "Not connected"
	status.isBusy -> "Syncing…"
	status.failure?.kind == "offline" -> "Offline"
	status.failure?.kind == "removed" -> "This phone was removed"
	status.failure?.kind == NO_ACCESS -> "Not allowed to use your files"
	status.failure != null -> "Something is wrong"
	status.problems.isNotEmpty() -> "Some files cannot sync"
	status.isLive -> "In sync"
	status.synced != null -> "Synced ${ago(status.synced, now)}"
	else -> "Not synced yet"
}

fun ago(time: Long, now: Long): String {
	val minutes = (now - time) / 60_000
	return when {
		minutes < 1 -> "just now"
		minutes < 60 -> "$minutes min ago"
		minutes < 48 * 60 -> "${minutes / 60} h ago"
		else -> "${minutes / (24 * 60)} days ago"
	}
}
