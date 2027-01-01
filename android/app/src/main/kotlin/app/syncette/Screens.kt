package app.syncette

import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocumentTree
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement.spacedBy
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment.Companion.CenterHorizontally
import androidx.compose.ui.Alignment.Companion.CenterVertically
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import android.content.ClipData
import android.content.ClipboardManager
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

/** Paths without the part that is the same for all. */
fun shortPath(path: String) = path.removePrefix(Environment.getExternalStorageDirectory().path + "/")

@Composable
fun SetUp(
	connecting: Connecting,
	access: Access,
	invite: String,
	setInvite: (String) -> Unit,
	allowFiles: () -> Unit,
	server: ServerStatus,
	logIn: (address: String, password: String) -> Unit,
	connect: (folder: String) -> Unit,
	start: (folder: String) -> Unit,
	forgetFailure: () -> Unit,
	/** Only if the phone has a folder already. */
	close: (() -> Unit)?,
) = Screen(top = {
	if (close == null) return@Screen Name()
	IconAction(R.drawable.back, "Back", close)
	Text("Add a folder", Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge)
}) {
	BackHandler(close != null) { close?.invoke() }
	var folder by rememberSaveable { mutableStateOf<String?>(null) }
	var isChoosing by remember { mutableStateOf(false) }
	if (close == null) Text("Sync files across your devices", Modifier.padding(top = 36.dp, bottom = 20.dp), style = MaterialTheme.typography.displaySmall)

	// Later on, that is not news.
	val first = if (close != null && access.files) 0 else 1
	if (first == 1) Step(1, if (access.files) "Syncette can use your files" else "Let Syncette use your files", access.files) {
		if (!access.files) {
			Small("Syncette only touches the folder that you choose next.")
			Action("Allow", isMain = true, press = allowFiles)
		}
	}
	Step(first + 1, folder?.let(::shortPath) ?: "Choose your folder", folder != null, { isChoosing = true }.takeIf { folder != null && !connecting.isBusy }) {
		if (folder == null) {
			Small("Any folder in the phone's own storage, such as your notes. An Obsidian vault works too, unless Obsidian keeps it in its own private storage.")
			Action("Choose", isMain = true, access.files) { isChoosing = true }
		}
	}
	val isReady = isInvite(invite)
	Step(first + 2, if (isReady && startsVault(invite)) "Start your new vault" else "Connect it", isDone = false) {
		if (!isReady) NewOrInvited(connecting, invite, setInvite, access.files && folder != null, server, logIn) { start(folder!!) }
		else {
			// Any web page can open an invite in this app, so it has to show where the files would go.
			Small("${folder?.let(::shortPath) ?: "Your folder"} will sync through ${serverOf(invite)}${if (close == null) ", whenever the phone is unlocked" else ""}. Files that are already in it are kept.")
			Action(if (startsVault(invite)) "Start the vault" else "Connect", isMain = true, access.files && folder != null && !connecting.isBusy) { connect(folder!!) }
			if (!access.files) Small("First let Syncette use your files, in step 1.") else if (folder == null) Small("First choose your folder, in step ${first + 1}.")
			if (!connecting.isBusy) TextButton({ setInvite("") }, Modifier.fillMaxWidth()) { Text("Use another invite") }
		}
		if (connecting.isBusy) LinearProgressIndicator(Modifier.fillMaxWidth())
		connecting.failure?.let { Wrong(it.text) }
	}
	if (isChoosing) FolderDialog({ isChoosing = false }) {
		folder = it
		isChoosing = false
		forgetFailure()
	}
}

/** A new vault needs a login on the server. One that exists needs an invite. */
@Composable
private fun NewOrInvited(connecting: Connecting, invite: String, setInvite: (String) -> Unit, canStart: Boolean, server: ServerStatus, logIn: (String, String) -> Unit, start: () -> Unit) {
	var isLoggingIn by remember { mutableStateOf(false) }
	var isPasting by rememberSaveable { mutableStateOf(false) }
	LaunchedEffect(server.isLoggedIn) {
		if (server.isLoggedIn && isLoggingIn) {
			isLoggingIn = false
			start()
		}
	}
	Action("Start a new vault", isMain = true, canStart && !connecting.isBusy) { if (server.isLoggedIn) start() else isLoggingIn = true }
	if (isLoggingIn) AlertDialog(
		onDismissRequest = { isLoggingIn = false },
		title = { Text("Log in to your server") },
		text = { Column(Modifier.verticalScroll(rememberScrollState()), spacedBy(12.dp)) { LogIn(server, logIn) } },
		confirmButton = {},
		dismissButton = { TextButton({ isLoggingIn = false }) { Text("Cancel") } },
	)
	// The app reads the code itself, so what is in it never goes through a web page.
	val scanner = rememberLauncherForActivityResult(ScanContract()) { scanned -> scanned.contents?.let(setInvite) }
	Action("Scan an invite", isMain = false, !connecting.isBusy) {
		scanner.launch(ScanOptions().setDesiredBarcodeFormats(ScanOptions.QR_CODE).setPrompt("Point at the code of the invite").setBeepEnabled(false).setOrientationLocked(false))
	}
	if (!isPasting && invite.isBlank()) return TextButton({ isPasting = true }, Modifier.fillMaxWidth()) { Text("Or paste an invite") }
	OutlinedTextField(invite, setInvite, Modifier.fillMaxWidth(), label = { Text("Invite") }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri), singleLine = true, shape = RoundedCornerShape(12.dp))
	if (invite.isNotBlank()) Wrong("This is not a complete invite. Scan it, or copy all of it again.")
}

@Composable
fun FolderDialog(close: () -> Unit, choose: (String) -> Unit) {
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
					found!!.isEmpty() -> Small("Press Another folder, and choose any folder, or make a new one. Looking for an Obsidian vault? None was found. Obsidian may keep it in its own private storage, which other apps cannot see.")
					else -> found!!.forEach { TextButton({ choose(it) }, Modifier.fillMaxWidth()) { Text(shortPath(it), Modifier.fillMaxWidth()) } }
				}
				if (isWrong) Wrong("Syncette cannot use that folder. Choose one in the phone's own storage.")
			}
		},
		confirmButton = { TextButton({ picker.launch(null) }) { Text("Another folder") } },
		dismissButton = { TextButton(close) { Text("Cancel") } },
	)
}

@Composable
fun Home(
	folders: List<Status>,
	access: Access,
	settings: Settings,
	allApps: () -> List<Choice>,
	choose: (Trigger) -> Unit,
	syncNow: () -> Unit,
	openAccessibility: () -> Unit,
	openAppInfo: () -> Unit,
	invite: (Status) -> Result<String>,
	leave: (List<Status>) -> Unit,
	addFolder: () -> Unit,
) {
	var trigger by remember { mutableStateOf(settings.trigger) }
	var isInSettings by rememberSaveable { mutableStateOf(false) }
	BackHandler(isInSettings) { isInSettings = false }
	if (!isInSettings) return Main(folders, access, trigger, syncNow, openAccessibility, openAppInfo, invite, leave, addFolder) { isInSettings = true }
	SettingsScreen(folders.any { it.isBusy }, access, settings, allApps, trigger, {
		trigger = it
		choose(it)
	}, openAccessibility, openAppInfo, { leave(folders) }) { isInSettings = false }
}

/** How the sync goes, and nothing that was settled before. */
@Composable
private fun Main(
	folders: List<Status>,
	access: Access,
	trigger: Trigger,
	syncNow: () -> Unit,
	openAccessibility: () -> Unit,
	openAppInfo: () -> Unit,
	invite: (Status) -> Result<String>,
	leave: (List<Status>) -> Unit,
	addFolder: () -> Unit,
	openSettings: () -> Unit,
) = Screen(glow(mood(together(folders), access)), {
	Name()
	NamedAction(R.drawable.settings, "Settings", openSettings)
}) {
	val status = together(folders) ?: return@Screen
	val only = folders.singleOrNull()
	var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
	LaunchedEffect(folders) {
		while (true) {
			now = System.currentTimeMillis()
			delay(10_000)
		}
	}
	var inviting by remember { mutableStateOf<Status?>(null) }

	Column(Modifier.fillMaxWidth().padding(top = 40.dp, bottom = 12.dp), spacedBy(8.dp), CenterHorizontally) {
		Emblem(mood(status, access), Modifier.padding(bottom = 20.dp))
		Text(headline(status, now), Modifier.semantics { heading() }, textAlign = TextAlign.Center, style = MaterialTheme.typography.displaySmall)
		if (only != null) Text(shortPath(only.folder), color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center)
	}
	// A failure for want of access has nothing to add once there is access again.
	val trouble = if (!access.files) "Syncette may not use your files any more. Allow it in Android's settings, under All files access." else status.failure?.takeIf { it.kind == "offline" || (only != null && it.kind != NO_ACCESS) }?.text
	if (trouble != null) Panel(edge = glow(mood(status, access))) {
		Text(trouble)
		if (status.failure != null && status.synced != null) Small("Last synced ${ago(status.synced, now)}. Your edits are safe on this phone until the next sync.")
	}
	Action("Sync now", isMain = true, !status.isBusy && access.files, syncNow)
	if (only != null) Action("Add a device", isMain = false) { inviting = only }
	else folders.forEach { folder -> FolderPanel(folder, { inviting = folder }) { leave(listOf(folder)) } }
	TextButton(addFolder, Modifier.fillMaxWidth()) { Text("Add a folder") }

	// After a change of mind, or if Android turned it off.
	if (trigger == Trigger.APP && !access.watching) Panel(edge = MaterialTheme.colorScheme.error) {
		Text("Syncette is off under Accessibility, so files only sync when you press Sync now.")
		TurnOn(openAccessibility, openAppInfo)
	}

	if (status.problems.isNotEmpty()) Heading("These files do not sync")
	for (folder in folders.filter { it.problems.isNotEmpty() }) Panel(edge = MaterialTheme.colorScheme.error) {
		if (only == null) Text(nameOf(folder), style = MaterialTheme.typography.titleMedium)
		folder.problems.forEach { Small(it) }
	}

	inviting?.let { folder -> InviteDialog(if (only != null) "Add a device" else "Add a device to ${nameOf(folder)}", { invite(folder) }) { inviting = null } }
}

private fun nameOf(folder: Status) = folder.folder.substringAfterLast('/')

/** One of several folders. */
@Composable
private fun FolderPanel(folder: Status, invite: () -> Unit, leave: () -> Unit) {
	// Without a connection, none of them sync. That is said once, above.
	val failure = folder.failure?.takeIf { it.kind != "offline" && it.kind != NO_ACCESS }
	Panel(edge = if (failure != null) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.outlineVariant) {
		Row(verticalAlignment = CenterVertically) {
			Column(Modifier.weight(1f)) {
				Text(nameOf(folder), Modifier.semantics { heading() }, style = MaterialTheme.typography.titleMedium)
				Small(shortPath(folder.folder))
			}
			// Its vault can no longer be reached from here, so there is nothing to lose.
			if (failure?.kind == "removed") TextButton(leave) { Text("Remove") } else TextButton(invite) { Text("Add a device") }
		}
		failure?.let { Wrong(it.text) }
	}
}

@Composable
private fun SettingsScreen(
	isBusy: Boolean,
	access: Access,
	settings: Settings,
	allApps: () -> List<Choice>,
	trigger: Trigger,
	choose: (Trigger) -> Unit,
	openAccessibility: () -> Unit,
	openAppInfo: () -> Unit,
	leave: () -> Unit,
	close: () -> Unit,
) = Screen(top = {
	IconAction(R.drawable.back, "Back", close)
	Text("Settings", Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge)
}) {
	var isLeaving by remember { mutableStateOf(false) }
	Heading("When to sync")
	WhenToSync(settings, allApps, trigger, choose)
	if (trigger == Trigger.APP && !access.watching) TurnOn(openAccessibility, openAppInfo)
	if (trigger == Trigger.UNLOCK && access.watching) {
		Small("Syncette does not need Accessibility any more. You can turn it off there.")
		Action("Open Accessibility", isMain = false, press = openAccessibility)
	}

	Heading("This phone")
	Action("Disconnect this phone", isMain = false, !isBusy) { isLeaving = true }
	if (isLeaving) AskToLeave(null, { isLeaving = false }, leave)
}

/** The choice between syncing all the time and only for certain apps. */
@Composable
private fun WhenToSync(settings: Settings, allApps: () -> List<Choice>, trigger: Trigger, choose: (Trigger) -> Unit) {
	var apps by remember { mutableStateOf(settings.apps) }
	var isChoosing by remember { mutableStateOf(false) }
	val names = remember { allApps() }
	val chosen = names.filter { it.id in apps }.joinToString(" or ") { it.name }
	Option("Whenever the phone is unlocked", "Files are usually up to date before you open them.", trigger == Trigger.UNLOCK) { choose(Trigger.UNLOCK) }
	Option("Only while I use certain apps", "Such as your notes app. Uses less battery.", trigger == Trigger.APP) { choose(Trigger.APP) }
	if (trigger == Trigger.APP) {
		Panel {
			Row(verticalAlignment = CenterVertically) {
				Text(chosen.ifEmpty { "No app chosen yet" }, Modifier.weight(1f))
				TextButton({ isChoosing = true }) { Text("Change") }
			}
		}
	}
	if (isChoosing) AppsDialog(names, apps, { isChoosing = false }) {
		settings.apps = it
		apps = it
	}
}

/** How to let Syncette notice which app is open. */
@Composable
private fun TurnOn(openAccessibility: () -> Unit, openAppInfo: () -> Unit) {
	var isRefused by remember { mutableStateOf(false) }
	Small("To notice which app is open, Syncette has to be turned on under Accessibility. It cannot read your screen.")
	Action("Turn on", isMain = true, press = openAccessibility)
	if (!isRefused) return TextButton({ isRefused = true }, Modifier.fillMaxWidth()) { Text("Android does not allow it?") }
	Small("Open the app info, press the three dots at the top, and choose Allow restricted settings. Then press Turn on again.")
	Action("Open app info", isMain = false, press = openAppInfo)
}

/** Shows an invite. A new one each time, because it works once. */
@Composable
fun InviteDialog(title: String, make: () -> Result<String>, close: () -> Unit) {
	var made by remember { mutableStateOf<Result<String>?>(null) }
	LaunchedEffect(Unit) { made = withContext(Dispatchers.IO) { make() } }
	var isPhone by remember { mutableStateOf(true) }
	AlertDialog(
		onDismissRequest = close,
		title = { Text(title) },
		text = {
			Column(Modifier.verticalScroll(rememberScrollState()), spacedBy(16.dp)) {
				SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
					SegmentedButton(isPhone, { isPhone = true }, SegmentedButtonDefaults.itemShape(0, 2)) { Text("Phone") }
					SegmentedButton(!isPhone, { isPhone = false }, SegmentedButtonDefaults.itemShape(1, 2)) { Text("Computer") }
				}
				if (made == null) LinearProgressIndicator(Modifier.fillMaxWidth())
				made?.exceptionOrNull()?.let { Wrong(it.message.orEmpty()) }
				made?.getOrNull()?.let { invite ->
					if (isPhone) {
						Small("Scan this with the other phone:")
						QrCode(invite)
					} else {
						Small("Run this on the computer, with your own folder:")
						Copies("syncette connect ~/my-folder $invite")
					}
				}
			}
		},
		confirmButton = { TextButton(close) { Text("Done") } },
	)
}

/** Something to copy, with its button. Only its start is shown if it is long. Copying takes all of it. */
@Composable
private fun Copies(text: String) {
	val clipboard = LocalContext.current.getSystemService(ClipboardManager::class.java)
	var isCopied by remember { mutableStateOf(false) }
	Text(
		text,
		Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.background, RoundedCornerShape(12.dp)).padding(14.dp),
		fontFamily = FontFamily.Monospace,
		maxLines = 3,
		overflow = TextOverflow.Ellipsis,
		style = MaterialTheme.typography.bodyMedium,
	)
	Action(if (isCopied) "Copied" else "Copy this command", isMain = true) {
		// Android then does not show the invite in the preview of what was copied.
		val secret = ClipData.newPlainText("Syncette invite", text).apply { description.extras = PersistableBundle().apply { putBoolean("android.content.extra.IS_SENSITIVE", true) } }
		clipboard.setPrimaryClip(secret)
		isCopied = true
	}
}

@Composable
private fun QrCode(text: String) {
	val code = remember(text) { QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, 0, 0) }
	// Always black on white, because many scanners cannot read the opposite.
	Canvas(Modifier.fillMaxWidth().aspectRatio(1f).clip(RoundedCornerShape(16.dp)).background(Color.White).semantics { contentDescription = "QR code of the invite" }) {
		val side = floor(size.width / code.width)
		val margin = floor((size.width - side * code.width) / 2)
		for (y in 0 until code.height) for (x in 0 until code.width) if (code[x, y]) drawRect(Color.Black, Offset(margin + x * side, margin + y * side), Size(side, side))
	}
}

@Composable
private fun Option(title: String, about: String, isChosen: Boolean, choose: () -> Unit) =
	Panel(Modifier.clip(RoundedCornerShape(20.dp)).selectable(isChosen, role = Role.RadioButton, onClick = choose), if (isChosen) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outlineVariant) {
		Row(horizontalArrangement = spacedBy(14.dp)) {
			RadioButton(isChosen, null, Modifier.padding(top = 2.dp))
			Column(verticalArrangement = spacedBy(4.dp)) {
				Text(title, style = MaterialTheme.typography.titleMedium)
				Small(about)
			}
		}
	}

private fun mood(status: Status?, access: Access) = when {
	!access.files || status == null -> Mood.WRONG
	status.isBusy -> Mood.BUSY
	status.failure?.kind == "offline" -> Mood.RESTING
	status.failure != null || status.problems.isNotEmpty() -> Mood.WRONG
	status.isLive || status.synced != null -> Mood.GOOD
	else -> Mood.RESTING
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
