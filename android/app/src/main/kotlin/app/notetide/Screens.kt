package app.notetide

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocumentTree
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement.spacedBy
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment.Companion.CenterVertically
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import android.Manifest.permission.POST_NOTIFICATIONS
import android.os.Build
import android.os.Environment
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

@Composable
fun NotetideTheme(content: @Composable () -> Unit) {
	val isDark = isSystemInDarkTheme()
	val context = LocalContext.current
	val colors = when {
		Build.VERSION.SDK_INT < 31 -> if (isDark) darkColorScheme() else lightColorScheme()
		isDark -> dynamicDarkColorScheme(context)
		else -> dynamicLightColorScheme(context)
	}
	MaterialTheme(colors, content = content)
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Screen(content: @Composable ColumnScope.() -> Unit) = Scaffold(topBar = { TopAppBar({ Text("Notetide") }) }) { inner ->
	Column(Modifier.padding(inner).imePadding().verticalScroll(rememberScrollState()).padding(16.dp), spacedBy(16.dp), content = content)
}

@Composable
private fun Section(title: String, isUrgent: Boolean = false, content: @Composable ColumnScope.() -> Unit) {
	val colors = if (isUrgent) CardDefaults.cardColors(MaterialTheme.colorScheme.errorContainer) else CardDefaults.cardColors()
	Card(Modifier.fillMaxWidth(), colors = colors) {
		Column(Modifier.padding(16.dp), spacedBy(8.dp)) {
			Text(title, style = MaterialTheme.typography.titleMedium)
			content()
		}
	}
}

@Composable
private fun Small(text: String) = Text(text, style = MaterialTheme.typography.bodyMedium)

/** Paths without the part that is the same for all. */
private fun shortPath(path: String) = path.removePrefix(Environment.getExternalStorageDirectory().path + "/")

@Composable
fun SetUp(status: Status, access: Access, link: String, setLink: (String) -> Unit, allowFiles: () -> Unit, connect: (folder: String) -> Unit) = Screen {
	var folder by rememberSaveable { mutableStateOf<String?>(null) }
	var isChoosing by remember { mutableStateOf(false) }
	Text("Keep your notes in sync with your other devices.")

	Section(if (access.files) "✓ Notetide can use your files" else "1. Let Notetide use your files") {
		if (!access.files) {
			Small("Notetide only touches the folder that you choose next.")
			Button(allowFiles) { Text("Allow") }
		}
	}
	Section(if (folder != null) "✓ Notes folder: ${shortPath(folder!!)}" else "2. Choose your notes folder") {
		if (folder == null) Small("This is usually your Obsidian vault. It has to be in the phone's own storage, not inside Obsidian.")
		OutlinedButton({ isChoosing = true }, enabled = access.files && !status.isBusy) { Text(if (folder == null) "Choose" else "Change") }
	}
	Section("3. Connect it") {
		Small("On your computer, run  notetide add-device  and scan the code that it shows with this phone's camera. Then press the button on the page that opens.")
		val server = serverOf(link)
		val missing = when {
			!access.files -> "First let Notetide use your files, in step 1."
			folder == null -> "First choose your notes folder, in step 2."
			link.isBlank() -> "Scan the code or paste the link first."
			server == null -> "This is not a complete link. Copy the whole link again."
			else -> null
		}
		val keyboard = LocalSoftwareKeyboardController.current
		val start = {
			keyboard?.hide()
			if (missing == null) connect(folder!!)
		}
		OutlinedTextField(
			link,
			setLink,
			Modifier.fillMaxWidth(),
			enabled = !status.isBusy,
			label = { Text("Or paste the link here") },
			// The keyboard covers the button below.
			keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go),
			keyboardActions = KeyboardActions { start() },
			singleLine = true,
		)
		folder?.let { Small("Files that are already in ${shortPath(it)} are kept, and go to your other devices too.") }
		// Any web page can open a link in this app, so it has to show where the notes would go.
		server?.let { Small("They will sync through the server $it.") }
		Button(start, enabled = missing == null && !status.isBusy) { Text("Connect") }
		missing?.let { Small(it) }
		if (status.isBusy) LinearProgressIndicator(Modifier.fillMaxWidth())
		status.failure?.let { Text(it.text, color = MaterialTheme.colorScheme.error) }
	}
	if (isChoosing) FolderDialog({ isChoosing = false }) {
		folder = it
		isChoosing = false
	}
}

@Composable
private fun FolderDialog(close: () -> Unit, choose: (String) -> Unit) {
	var found by remember { mutableStateOf<List<String>?>(null) }
	var isWrong by remember { mutableStateOf(false) }
	LaunchedEffect(Unit) { found = withContext(Dispatchers.IO) { findVaults() } }
	val picker = rememberLauncherForActivityResult(OpenDocumentTree()) { chosen ->
		val path = chosen?.let(::pathOf)
		isWrong = chosen != null && path == null
		path?.let(choose)
	}
	AlertDialog(
		onDismissRequest = close,
		title = { Text("Notes folder") },
		text = {
			Column(Modifier.verticalScroll(rememberScrollState()), spacedBy(8.dp)) {
				when {
					found == null -> LinearProgressIndicator(Modifier.fillMaxWidth())
					found!!.isEmpty() -> Small("No Obsidian vault found. Obsidian may keep it in its own private storage, which other apps cannot see. You can also choose or make an empty folder, and open it as a vault in Obsidian later.")
					else -> found!!.forEach { TextButton({ choose(it) }, Modifier.fillMaxWidth()) { Text(shortPath(it), Modifier.fillMaxWidth()) } }
				}
				if (isWrong) Text("Notetide cannot use that folder. Choose one in the phone's own storage.", color = MaterialTheme.colorScheme.error)
			}
		},
		confirmButton = { TextButton({ picker.launch(null) }) { Text("Another folder") } },
		dismissButton = { TextButton(close) { Text("Cancel") } },
	)
}

@Composable
fun Home(
	status: Status,
	access: Access,
	settings: Settings,
	allApps: () -> List<Choice>,
	choose: (Trigger) -> Unit,
	syncNow: () -> Unit,
	openAccessibility: () -> Unit,
	openAppInfo: () -> Unit,
	leave: () -> Unit,
) = Screen {
	var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
	LaunchedEffect(status) {
		while (true) {
			now = System.currentTimeMillis()
			delay(10_000)
		}
	}
	var trigger by remember { mutableStateOf(settings.trigger) }
	// Syncing works without it too, so the answer does not matter.
	val askToNotify = rememberLauncherForActivityResult(RequestPermission()) {}
	LaunchedEffect(trigger) {
		if (trigger == Trigger.UNLOCK && Build.VERSION.SDK_INT >= 33 && !settings.askedToNotify) {
			settings.askedToNotify = true
			askToNotify.launch(POST_NOTIFICATIONS)
		}
	}
	var apps by remember { mutableStateOf(settings.apps) }
	var isChoosing by remember { mutableStateOf(false) }
	var isLeaving by remember { mutableStateOf(false) }
	val names = remember { allApps() }
	val chosen = names.filter { it.id in apps }.joinToString(" or ") { it.name }.ifEmpty { "certain apps" }

	Section(headline(status, now), isUrgent = status.failure != null) {
		Small(shortPath(status.folder.orEmpty()))
		if (status.isBusy) LinearProgressIndicator(Modifier.fillMaxWidth())
		// What to do about a missing permission is below.
		status.failure?.takeIf { it.kind != NO_ACCESS }?.let { Small(it.text) }
		if (status.failure != null && status.synced != null) Small("Last synced ${ago(status.synced, now)}. Your edits are safe on this phone until the next sync.")
		Button(syncNow, Modifier.fillMaxWidth().height(56.dp), enabled = !status.isBusy && access.files) { Text("Sync now") }
		if (!access.files) Text("Notetide may not use your files any more. Allow it in Android's settings, under All files access.", color = MaterialTheme.colorScheme.error)
	}

	Section("When to sync") {
		Option("Whenever the phone is unlocked", "Works right away. Notes are usually up to date before you open them. Android shows a notification, which you can hide.", trigger == Trigger.UNLOCK) {
			trigger = Trigger.UNLOCK
			choose(Trigger.UNLOCK)
		}
		Option("Only while I use $chosen", if (access.watching) "Uses less battery. ✓ Set up in Android's settings." else "Uses less battery, but takes a few steps in Android's settings.", trigger == Trigger.APP) {
			trigger = Trigger.APP
			choose(Trigger.APP)
		}
		if (trigger == Trigger.APP) TextButton({ isChoosing = true }) { Text("Choose apps") }
	}

	if (trigger == Trigger.APP && !access.watching) Section("Finish setting this up") {
		Small("Until then, your notes only sync when you press Sync now.")
		Small("1. Open Accessibility, press Notetide, and turn it on. Android then tells Notetide which app is open. Notetide cannot read your screen.")
		Button(openAccessibility) { Text("Open Accessibility") }
		Small("2. Did Android refuse? Open the app info, press the three dots at the top, and choose Allow restricted settings. Then do step 1 again.")
		OutlinedButton(openAppInfo) { Text("Open app info") }
	}
	if (trigger == Trigger.UNLOCK && access.watching) Section("Accessibility is not needed any more") {
		Small("You can turn off Notetide there.")
		TextButton(openAccessibility) { Text("Open Accessibility") }
	}

	if (status.problems.isNotEmpty()) Section("These files do not sync") { status.problems.forEach { Small(it) } }

	Section("Recent") {
		if (status.recent.isEmpty()) Small("Nothing yet.")
		status.recent.take(30).forEach { Small("${it.text}  ·  ${ago(it.time, now)}") }
	}
	TextButton({ isLeaving = true }, enabled = !status.isBusy) { Text("Disconnect this phone") }

	if (isChoosing) AppsDialog(names, apps, { isChoosing = false }) {
		settings.apps = it
		apps = it
	}
	if (isLeaving) AlertDialog(
		onDismissRequest = { isLeaving = false },
		title = { Text("Disconnect this phone?") },
		text = { Text("Your notes stay on this phone, but stop syncing. To connect it again, you need a new link from your computer.") },
		confirmButton = {
			TextButton({
				isLeaving = false
				leave()
			}) { Text("Disconnect") }
		},
		dismissButton = { TextButton({ isLeaving = false }) { Text("Cancel") } },
	)
}

@Composable
private fun Option(title: String, about: String, isChosen: Boolean, choose: () -> Unit) =
	Row(Modifier.fillMaxWidth().selectable(isChosen, role = Role.RadioButton, onClick = choose), spacedBy(12.dp), CenterVertically) {
		RadioButton(isChosen, null)
		Column {
			Text(title)
			Small(about)
		}
	}

@Composable
private fun AppsDialog(all: List<Choice>, chosen: Set<String>, close: () -> Unit, choose: (Set<String>) -> Unit) = AlertDialog(
	onDismissRequest = close,
	title = { Text("Sync while I use") },
	text = {
		// The chosen ones first. Their order stays while the dialog is open.
		val sorted = remember { all.sortedByDescending { it.id in chosen } }
		LazyColumn(Modifier.heightIn(max = 400.dp)) {
			items(sorted, { it.id }) { app ->
				val toggle = { choose(if (app.id in chosen) chosen - app.id else chosen + app.id) }
				Row(Modifier.fillMaxWidth().clickable(onClick = toggle), verticalAlignment = CenterVertically) {
					Checkbox(app.id in chosen, { toggle() })
					Text(app.name)
				}
			}
		}
	},
	confirmButton = { TextButton(close) { Text("Done") } },
)
