package app.syncette

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocumentTree
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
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
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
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
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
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

/** Paths without the part that is the same for all. */
private fun shortPath(path: String) = path.removePrefix(Environment.getExternalStorageDirectory().path + "/")

@Composable
fun SetUp(
	status: Status,
	access: Access,
	settings: Settings,
	allApps: () -> List<Choice>,
	choose: (Trigger) -> Unit,
	invite: String,
	setInvite: (String) -> Unit,
	allowFiles: () -> Unit,
	connect: (folder: String) -> Unit,
) = Screen {
	var folder by rememberSaveable { mutableStateOf<String?>(null) }
	var isChoosing by remember { mutableStateOf(false) }
	var trigger by remember { mutableStateOf(settings.trigger) }
	Text("Sync files across your devices", Modifier.padding(top = 36.dp, bottom = 20.dp), style = MaterialTheme.typography.displaySmall)

	Step(1, if (access.files) "Syncette can use your files" else "Let Syncette use your files", access.files) {
		if (!access.files) {
			Small("Syncette only touches the folder that you choose next.")
			Action("Allow", isMain = true, press = allowFiles)
		}
	}
	Step(2, folder?.let(::shortPath) ?: "Choose your folder", folder != null, { isChoosing = true }.takeIf { folder != null && !status.isBusy }) {
		if (folder == null) {
			Small("Any folder in the phone's own storage, such as your notes. An Obsidian vault works too, unless Obsidian keeps it in its own private storage.")
			Action("Choose", isMain = true, access.files) { isChoosing = true }
		}
	}
	Step(3, "Choose when to sync", isDone = false) {
		WhenToSync(settings, access, allApps, trigger) {
			trigger = it
			choose(it)
		}
		if (trigger == Trigger.APP && !access.watching) Small("Syncette shows you those steps once you are connected.")
	}
	val server = serverOf(invite)
	val isNew = server != null && startsVault(invite)
	Step(4, if (isNew) "Start your new vault" else "Connect it", isDone = false) {
		if (server == null) {
			Small("You need an invite.")
			Small("For a new vault: open your server's page, on this phone or on another screen, and press New vault.")
			Small("For a vault that you have: press Add a device in the app on a connected phone, or run \"syncette add-device\" on a connected computer.")
		}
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
		Action("Scan an invite", isMain = access.files && folder != null && server == null, !status.isBusy) {
			scanner.launch(ScanOptions().setDesiredBarcodeFormats(ScanOptions.QR_CODE).setPrompt("Point at the code of the invite").setBeepEnabled(false).setOrientationLocked(false))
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
			shape = RoundedCornerShape(12.dp),
		)
		folder?.let { Small("Files that are already in ${shortPath(it)} are kept, and go to your other devices too.") }
		// Any web page can open an invite in this app, so it has to show where the files would go.
		server?.let { Small("Your files will sync through the server $it.") }
		Action(if (isNew) "Start the vault" else "Connect", isMain = true, missing == null && !status.isBusy, start)
		missing?.let { Small(it) }
		if (status.isBusy) LinearProgressIndicator(Modifier.fillMaxWidth())
		status.failure?.let { Wrong(it.text) }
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
) = Screen(glow(mood(status, access))) {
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
	var isLeaving by remember { mutableStateOf(false) }
	var isInviting by remember { mutableStateOf(false) }

	Column(Modifier.fillMaxWidth().padding(top = 40.dp, bottom = 12.dp), spacedBy(8.dp), CenterHorizontally) {
		Emblem(mood(status, access), Modifier.padding(bottom = 20.dp))
		Text(headline(status, now), Modifier.semantics { heading() }, textAlign = TextAlign.Center, style = MaterialTheme.typography.displaySmall)
		Text(shortPath(status.folder.orEmpty()), color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center)
	}
	// A failure for want of access has nothing to add once there is access again.
	val trouble = if (!access.files) "Syncette may not use your files any more. Allow it in Android's settings, under All files access." else status.failure?.takeIf { it.kind != NO_ACCESS }?.text
	if (trouble != null) Panel(edge = glow(mood(status, access))) {
		Text(trouble)
		if (status.failure != null && status.synced != null) Small("Last synced ${ago(status.synced, now)}. Your edits are safe on this phone until the next sync.")
	}
	Action("Sync now", isMain = true, !status.isBusy && access.files, syncNow)

	if (status.problems.isNotEmpty()) {
		Heading("These files do not sync")
		Panel(edge = MaterialTheme.colorScheme.error) { status.problems.forEach { Small(it) } }
	}

	Heading("When to sync")
	WhenToSync(settings, access, allApps, trigger) {
		trigger = it
		choose(it)
	}

	if (trigger == Trigger.APP && !access.watching) {
		Heading("Finish setting this up")
		Small("Until then, your files only sync when you press Sync now.")
		Step(1, "Turn on Syncette", isDone = false) {
			Small("Open Accessibility, press Syncette, and turn it on. Android then tells Syncette which app is open. Syncette cannot read your screen.")
			Action("Open Accessibility", isMain = true, press = openAccessibility)
		}
		Step(2, "Did Android refuse?", isDone = false) {
			Small("Open the app info, press the three dots at the top, and choose Allow restricted settings. Then do step 1 again.")
			Action("Open app info", isMain = false, press = openAppInfo)
		}
	}
	if (trigger == Trigger.UNLOCK && access.watching) {
		Heading("Accessibility is not needed any more")
		Small("You can turn off Syncette there.")
		Action("Open Accessibility", isMain = false, press = openAccessibility)
	}

	Heading("Recent")
	Panel {
		if (status.recent.isEmpty()) Small("Nothing yet.")
		status.recent.take(30).forEachIndexed { n, entry ->
			if (n > 0) HorizontalDivider()
			Row(horizontalArrangement = spacedBy(16.dp)) {
				Text(entry.text, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
				Small(ago(entry.time, now))
			}
		}
	}

	Heading("Devices")
	Action("Add a device", isMain = false) { isInviting = true }
	TextButton({ isLeaving = true }, Modifier.fillMaxWidth(), enabled = !status.isBusy) { Text("Disconnect this phone", color = MaterialTheme.colorScheme.onSurfaceVariant) }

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

/** The choice between syncing all the time and only for certain apps. */
@Composable
private fun WhenToSync(settings: Settings, access: Access, allApps: () -> List<Choice>, trigger: Trigger, choose: (Trigger) -> Unit) {
	var apps by remember { mutableStateOf(settings.apps) }
	var isChoosing by remember { mutableStateOf(false) }
	val names = remember { allApps() }
	val chosen = names.filter { it.id in apps }.joinToString(" or ") { it.name }
	Option("Whenever the phone is unlocked", "Works right away. Files are usually up to date before you open them. Android shows a notification, which you can hide.", trigger == Trigger.UNLOCK) { choose(Trigger.UNLOCK) }
	Option("Only while I use certain apps", "Such as your notes app. Uses less battery" + if (access.watching) ". ✓ Set up in Android's settings." else ", but takes a few steps in Android's settings.", trigger == Trigger.APP) { choose(Trigger.APP) }
	if (trigger == Trigger.APP) {
		Small(if (chosen.isEmpty()) "No app is chosen yet, so nothing starts a sync." else "Syncs while you use $chosen.")
		Action("Choose apps", isMain = false) { isChoosing = true }
	}
	if (isChoosing) AppsDialog(names, apps, { isChoosing = false }) {
		settings.apps = it
		apps = it
	}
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
				made?.exceptionOrNull()?.let { Wrong(it.message.orEmpty()) }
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

private fun mood(status: Status, access: Access) = when {
	!access.files -> Mood.WRONG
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
