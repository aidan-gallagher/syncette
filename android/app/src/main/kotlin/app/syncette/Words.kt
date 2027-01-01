package app.syncette

import java.util.Locale
import kotlin.math.ceil

/** How all folders do, as if they were one. What is wrong in any of them comes first. Nothing without a folder. */
fun together(folders: List<Status>): Status? {
	if (folders.size < 2) return folders.firstOrNull()
	val failures = folders.mapNotNull { it.failure }
	// This phone can be removed from one vault and not from the others.
	val failure = (failures.firstOrNull { it.kind != "offline" } ?: failures.firstOrNull())?.let { if (it.kind == "removed") it.copy(kind = "other") else it }
	val synced = folders.map { it.synced }
	return Status(
		"", "", folders.any { it.isBusy }, folders.all { it.isLive },
		if (null in synced) null else synced.filterNotNull().min(), failure, folders.flatMap { it.problems },
	)
}

/** One line that says how things are. */
fun headline(status: Status?, now: Long): String = when {
	status == null -> "Not connected"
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

/** How a device does, in the same words as on the server's page. */
fun stateOf(device: Device, now: Long): Pair<String, Mood> = when {
	device.isStuck -> "Some files can’t sync" to Mood.WRONG
	// Out of reach, it can have edits that nobody knows of yet.
	!device.isOnline -> (device.synced?.let { "Last synced ${ago(it, now)}" } ?: device.seen?.let { "Last seen ${ago(it, now)}" } ?: "Not synced yet") to Mood.RESTING
	device.isComplete == null -> "Online" to Mood.GOOD
	device.isComplete -> "Fully synced" to Mood.GOOD
	else -> "Syncing" to Mood.BUSY
}

fun sizeOf(bytes: Long): String {
	val units = listOf("KB", "MB", "GB", "TB")
	var amount = ceil(bytes / 1000.0)
	var unit = 0
	while (amount >= 999.5 && unit < units.lastIndex) {
		amount /= 1000
		unit++
	}
	return "%.${if (unit > 0 && amount < 10) 1 else 0}f ${units[unit]}".format(Locale.ROOT, amount)
}
