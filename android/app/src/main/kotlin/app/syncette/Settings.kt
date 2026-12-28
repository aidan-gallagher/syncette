package app.syncette

import android.content.Context
import android.net.Uri
import android.os.Environment
import android.provider.DocumentsContract
import java.io.File
import java.net.URI

const val OBSIDIAN = "md.obsidian"
/** How deep to look for vaults in the phone's storage. */
private const val DEPTH = 4

/** What the user chose. */
class Settings(context: Context) {
	private val saved = context.getSharedPreferences("settings", Context.MODE_PRIVATE)

	/** The folder that is connected, if one is. */
	var folder: String?
		get() = saved.getString("folder", null)
		set(value) = saved.edit().putString("folder", value).apply()

	var trigger: Trigger
		get() = if (saved.getBoolean("unlocked", true)) Trigger.UNLOCK else Trigger.APP
		set(value) = saved.edit().putBoolean("unlocked", value == Trigger.UNLOCK).apply()

	/** A phone that was set up before there was a choice keeps syncing in the way that it did. */
	fun keepOldWay(isWatching: Boolean) {
		if (!saved.contains("unlocked")) trigger = if (isWatching) Trigger.APP else Trigger.UNLOCK
	}

	/** Whether the user was asked to allow the notification. Once is enough. */
	var askedToNotify: Boolean
		get() = saved.getBoolean("askedToNotify", false)
		set(value) = saved.edit().putBoolean("askedToNotify", value).apply()

	/** The apps that files sync for. */
	var apps: Set<String>
		get() = saved.getStringSet("apps", null) ?: setOf(OBSIDIAN)
		set(value) = saved.edit().putStringSet("apps", value).apply()
}

/** Folders that Obsidian has opened as a vault. */
fun findVaults(root: File = Environment.getExternalStorageDirectory()): List<String> =
	root.walkTopDown().maxDepth(DEPTH).onEnter { it == root || (!it.name.startsWith(".") && it.name != "Android") }
		.filter { it.isDirectory && File(it, ".obsidian").isDirectory }.map { it.path }.toList()

/** The path of a folder that was chosen in Android's own screen, which names it in another way. Returns null if it has none. */
fun pathOf(chosen: Uri): String? {
	val (volume, path) = DocumentsContract.getTreeDocumentId(chosen).split(":", limit = 2).takeIf { it.size == 2 } ?: return null
	if (path.isEmpty() || path.startsWith("/")) return null
	val root = if (volume == "primary") Environment.getExternalStorageDirectory() else File("/storage", volume)
	return File(root, path).takeIf { it.isDirectory }?.path
}

/** The link in what was pasted or opened. Browsers only pass on links to the app if they do not start with https. */
fun webLink(pasted: String): String {
	// The computer shows a whole command, with the link between quote marks.
	val link = Regex("(https?|syncette)://[^\\s'\"]+").find(pasted)?.value ?: pasted.trim()
	val rest = link.removePrefix("syncette://")
	if (rest == link) return rest
	val isLocal = Regex("^(localhost|127\\.0\\.0\\.1)[:/]").containsMatchIn(rest)
	return (if (isLocal) "http://" else "https://") + rest
}

/** The server that a pasted or opened link leads to. Returns null if it is not a link. */
fun serverOf(pasted: String): String? = runCatching { URI(webLink(pasted)).host }.getOrNull()
