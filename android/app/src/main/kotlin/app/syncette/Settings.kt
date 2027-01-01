package app.syncette

import android.content.Context
import android.net.Uri
import android.os.Environment
import android.provider.DocumentsContract
import androidx.core.content.edit
import java.io.File
import java.net.URI
import org.json.JSONObject

const val OBSIDIAN = "md.obsidian"
/** How deep to look for vaults in the phone's storage. */
private const val DEPTH = 4

/** What the user chose. */
class Settings(context: Context) {
	private val saved = context.getSharedPreferences("settings", Context.MODE_PRIVATE)

	/** The folders that are connected, each by an ID of its own. */
	var folders: Map<String, String>
		get() = JSONObject(saved.getString("folders", null) ?: "{}").let { all -> all.keys().asSequence().associateWith(all::getString) }
		// Written at once, because a connection that is not listed is thrown away.
		set(value) = saved.edit(commit = true) { putString("folders", JSONObject(value).toString()) }

	var trigger: Trigger
		get() = if (saved.getBoolean("unlocked", true)) Trigger.UNLOCK else Trigger.APP
		set(value) = saved.edit().putBoolean("unlocked", value == Trigger.UNLOCK).apply()

	/** A phone that was set up before there was a choice keeps syncing in the way that it did. */
	fun keepOldWay(isWatching: Boolean) {
		if (!saved.contains("unlocked")) trigger = if (isWatching) Trigger.APP else Trigger.UNLOCK
	}

	/** The apps that files sync for. */
	var apps: Set<String>
		get() = saved.getStringSet("apps", null) ?: setOf(OBSIDIAN)
		set(value) = saved.edit().putStringSet("apps", value).apply()
}

/** Folders that Obsidian has opened as a vault. */
fun findVaults(root: File = Environment.getExternalStorageDirectory()): List<String> =
	root.walkTopDown().maxDepth(DEPTH).onEnter { it == root || (!it.name.startsWith(".") && it.name != "Android") }
		.filter { it.isDirectory && File(it, ".obsidian").isDirectory }.map { it.path }.toList()

/** Whether one is the other, or is inside it. Then each file would sync twice. Phones do not tell capitals apart. */
fun overlap(one: String, other: String): Boolean {
	val (a, b) = listOf(one, other).map { "${File(it).canonicalPath.lowercase()}/" }
	return a.startsWith(b) || b.startsWith(a)
}

/** The path of a folder that was chosen in Android's own screen, which names it in another way. Returns null if it has none. */
fun pathOf(chosen: Uri): String? {
	val (volume, path) = DocumentsContract.getTreeDocumentId(chosen).split(":", limit = 2).takeIf { it.size == 2 } ?: return null
	if (path.isEmpty() || path.startsWith("/")) return null
	val root = if (volume == "primary") Environment.getExternalStorageDirectory() else File("/storage", volume)
	return File(root, path).takeIf { it.isDirectory }?.path
}

/** The invite in what was scanned, pasted or opened. Browsers only pass on an address to the app if it does not start with https. */
fun webInvite(pasted: String): String {
	// People also copy some of the text around it.
	val invite = Regex("(https?|syncette)://[^\\s'\"]+").find(pasted)?.value ?: pasted.trim()
	val rest = invite.removePrefix("syncette://")
	if (rest == invite) return rest
	val isLocal = Regex("^(localhost|127\\.0\\.0\\.1)[:/]").containsMatchIn(rest)
	return (if (isLocal) "http://" else "https://") + rest
}

/** The server that an invite leads to. Returns null if it is not an address. */
fun serverOf(pasted: String): String? = runCatching { URI(webInvite(pasted)).host }.getOrNull()

/** Whether this is all of an invite, as far as that shows. */
fun isInvite(pasted: String): Boolean = serverOf(pasted) != null && Regex("/invite#(start|join)=[\\w.-]{40,}$").containsMatchIn(webInvite(pasted))

/** Whether an invite is for a new vault, and not for one that exists. */
fun startsVault(pasted: String): Boolean = "/invite#start=" in pasted
