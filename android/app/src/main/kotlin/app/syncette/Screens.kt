package app.syncette

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocumentTree
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement.spacedBy
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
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
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import android.Manifest.permission.POST_NOTIFICATIONS
import android.content.ClipData
import android.content.ClipboardManager
import android.os.Build
import android.os.Environment
import android.os.PersistableBundle
import com.google.zxing.BarcodeFormat
import com.google.zxing.qrcode.QRCodeWriter
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import kotlin.math.floor

@Composable
fun SyncetteTheme(content: @Composable () -> Unit) {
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
private fun Screen(content: @Composable ColumnScope.() -> Unit) = Scaffold(topBar = { TopAppBar({ Text("Syncette") }) }) { inner ->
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
fun SetUp(status: Status, access: Access, invite: String, setInvite: (String) -> Unit, allowFiles: () -> Unit, connect: (folder: String) -> Unit) = Screen {
	var folder by rememberSaveable { mutableStateOf<String?>(null) }
	var isChoosing by remember { mutableStateOf(false) }
	Text("Keep your files in sync with your other devices.")

	Section(if (access.files) "✓ Syncette can use your files" else "1. Let Syncette use your files") {
		if (!access.files) {
			Small("Syncette only touches the folder that you choose next.")
			Button(allowFiles) { Text("Allow") }
		}
	}
	Section(if (folder != null) "✓ Folder: ${shortPath(folder!!)}" else "2. Choose your folder") {
		if (folder == null) Small("This is usually your Obsidian vault. It has to be in the phone's own storage, not inside Obsidian.")
		OutlinedButton({ isChoosing = true }, enabled = access.files && !status.isBusy) { Text(if (folder == null) "Choose" else "Change") }
	}
	Section("3. Connect it") {
		Small("You need an invite. A connected computer shows one if you run \"syncette add-device\", and a connected phone if you press Add a device. For a new vault, open your server's address in a browser.")
		val server = serverOf(invite)
		val missing = when {
			!access.files -> "First let Syncette use your files, in step 1."
			folder == null -> "First choose your folder, in step 2."
			invite.isBlank() -> "Scan or paste an invite first."
			server == null -> "This is not a complete invite. Scan it, or copy all of it again."
			else -> null
		}
		val keyboard = LocalSoftwareKeyboardController.current
		val start = {
			keyboard?.hide()
			if (missing == null) connect(folder!!)
		}
		// The app reads the code itself, so what is in it never goes through a web page.
		val scanner = rememberLauncherForActivityResult(ScanContract()) { scanned -> scanned.contents?.let(setInvite) }
		OutlinedButton({ scanner.launch(ScanOptions().setDesiredBarcodeFormats(ScanOptions.QR_CODE).setPrompt("Point at the code of the invite").setBeepEnabled(false).setOrientationLocked(false)) }, enabled = !status.isBusy) {
			Text("Scan an invite")
		}
		OutlinedTextField(
			invite,
			setInvite,
			Modifier.fillMaxWidth(),
			enabled = !status.isBusy,
			label = { Text("Or paste it here") },
			// The keyboard covers the button below.
			keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go),
			keyboardActions = KeyboardActions { start() },
			singleLine = true,
		)
		folder?.let { Small("Files that are already in ${shortPath(it)} are kept, and go to your other devices too.") }
		// Any web page can open an invite in this app, so it has to show where the files would go.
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
		title = { Text("Folder") },
		text = {
			Column(Modifier.verticalScroll(rememberScrollState()), spacedBy(8.dp)) {
				when {
					found == null -> LinearProgressIndicator(Modifier.fillMaxWidth())
					found!!.isEmpty() -> Small("No Obsidian vault found. Obsidian may keep it in its own private storage, which other apps cannot see. You can also choose or make an empty folder, and open it as a vault in Obsidian later.")
					else -> found!!.forEach { TextButton({ choose(it) }, Modifier.fillMaxWidth()) { Text(shortPath(it), Modifier.fillMaxWidth()) } }
				}
				if (isWrong) Text("Syncette cannot use that folder. Choose one in the phone's own storage.", color = MaterialTheme.colorScheme.error)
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
	invite: () -> Result<String>,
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
	var isInviting by remember { mutableStateOf(false) }
	val names = remember { allApps() }
	val chosen = names.filter { it.id in apps }.joinToString(" or ") { it.name }.ifEmpty { "certain apps" }

	Section(headline(status, now), isUrgent = status.failure != null) {
		Small(shortPath(status.folder.orEmpty()))
		if (status.isBusy) LinearProgressIndicator(Modifier.fillMaxWidth())
		// What to do about a missing permission is below.
		status.failure?.takeIf { it.kind != NO_ACCESS }?.let { Small(it.text) }
		if (status.failure != null && status.synced != null) Small("Last synced ${ago(status.synced, now)}. Your edits are safe on this phone until the next sync.")
		Button(syncNow, Modifier.fillMaxWidth().height(56.dp), enabled = !status.isBusy && access.files) { Text("Sync now") }
		if (!access.files) Text("Syncette may not use your files any more. Allow it in Android's settings, under All files access.", color = MaterialTheme.colorScheme.error)
	}

	Section("When to sync") {
		Option("Whenever the phone is unlocked", "Works right away. Files are usually up to date before you open them. Android shows a notification, which you can hide.", trigger == Trigger.UNLOCK) {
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
		Small("Until then, your files only sync when you press Sync now.")
		Small("1. Open Accessibility, press Syncette, and turn it on. Android then tells Syncette which app is open. Syncette cannot read your screen.")
		Button(openAccessibility) { Text("Open Accessibility") }
		Small("2. Did Android refuse? Open the app info, press the three dots at the top, and choose Allow restricted settings. Then do step 1 again.")
		OutlinedButton(openAppInfo) { Text("Open app info") }
	}
	if (trigger == Trigger.UNLOCK && access.watching) Section("Accessibility is not needed any more") {
		Small("You can turn off Syncette there.")
		TextButton(openAccessibility) { Text("Open Accessibility") }
	}

	if (status.problems.isNotEmpty()) Section("These files do not sync") { status.problems.forEach { Small(it) } }

	Section("Recent") {
		if (status.recent.isEmpty()) Small("Nothing yet.")
		status.recent.take(30).forEach { Small("${it.text}  ·  ${ago(it.time, now)}") }
	}
	OutlinedButton({ isInviting = true }) { Text("Add a device") }
	TextButton({ isLeaving = true }, enabled = !status.isBusy) { Text("Disconnect this phone") }

	if (isChoosing) AppsDialog(names, apps, { isChoosing = false }) {
		settings.apps = it
		apps = it
	}
	if (isInviting) InviteDialog(invite) { isInviting = false }
	if (isLeaving) AlertDialog(
		onDismissRequest = { isLeaving = false },
		title = { Text("Disconnect this phone?") },
		text = { Text("Your files stay on this phone, but stop syncing. To connect it again, you need an invite from another device.") },
		confirmButton = {
			TextButton({
				isLeaving = false
				leave()
			}) { Text("Disconnect") }
		},
		dismissButton = { TextButton({ isLeaving = false }) { Text("Cancel") } },
	)
}

/** Shows an invite for one more device. A new one each time, because it works once. */
@Composable
private fun InviteDialog(make: () -> Result<String>, close: () -> Unit) {
	var made by remember { mutableStateOf<Result<String>?>(null) }
	LaunchedEffect(Unit) { made = withContext(Dispatchers.IO) { make() } }
	val clipboard = LocalContext.current.getSystemService(ClipboardManager::class.java)
	val invite = made?.getOrNull()
	AlertDialog(
		onDismissRequest = close,
		title = { Text("Add a device") },
		text = {
			Column(Modifier.verticalScroll(rememberScrollState()), spacedBy(12.dp)) {
				if (made == null) LinearProgressIndicator(Modifier.fillMaxWidth())
				made?.exceptionOrNull()?.let { Text(it.message.orEmpty(), color = MaterialTheme.colorScheme.error) }
				invite?.let {
					QrCode(it)
					Small("On a phone, scan this in the Syncette app. On a computer, run \"syncette connect <folder> <invite>\".")
					Small("It works once, within ten minutes. Anyone who has it can read your files, so send it only privately.")
				}
			}
		},
		confirmButton = {
			TextButton(
				{
					// Android then does not show it in the preview of what was copied.
					val secret = ClipData.newPlainText("Syncette invite", invite).apply { description.extras = PersistableBundle().apply { putBoolean("android.content.extra.IS_SENSITIVE", true) } }
					clipboard.setPrimaryClip(secret)
				},
				enabled = invite != null,
			) { Text("Copy invite") }
		},
		dismissButton = { TextButton(close) { Text("Close") } },
	)
}

@Composable
private fun QrCode(text: String) {
	val code = remember(text) { QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, 0, 0) }
	// Always black on white, because many scanners cannot read the opposite.
	Canvas(Modifier.fillMaxWidth().aspectRatio(1f).background(Color.White).semantics { contentDescription = "QR code of the invite" }) {
		val side = floor(size.width / code.width)
		val margin = floor((size.width - side * code.width) / 2)
		for (y in 0 until code.height) for (x in 0 until code.width) if (code[x, y]) drawRect(Color.Black, Offset(margin + x * side, margin + y * side), Size(side, side))
	}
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
