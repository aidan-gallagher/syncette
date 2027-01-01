package app.syncette

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement.spacedBy
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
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
import androidx.compose.ui.Alignment.Companion.End
import androidx.compose.ui.Alignment.Companion.TopCenter
import androidx.compose.ui.Alignment.Companion.TopEnd
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentType
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.delay

private const val REFRESH_EVERY_MS = 10_000L

/** The same as the server's own page. */
@Composable
fun ServerScreen(
	server: Server,
	status: ServerStatus,
	access: Access,
	allowFiles: () -> Unit,
	folders: List<Status>,
	connecting: Connecting,
	start: (folder: String) -> Unit,
	forgetFailure: () -> Unit,
) = Screen {
	var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
	val lifecycle = LocalLifecycleOwner.current.lifecycle
	LaunchedEffect(lifecycle) {
		lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
			while (true) {
				server.refresh()
				now = System.currentTimeMillis()
				delay(REFRESH_EVERY_MS)
			}
		}
	}
	if (!status.isLoggedIn) {
		Text("Your server", Modifier.padding(top = 36.dp, bottom = 8.dp).semantics { heading() }, style = MaterialTheme.typography.displaySmall)
		return@Screen Panel { LogIn(status) { address, password -> server.logIn(address, password) } }
	}

	var isStarting by remember { mutableStateOf(false) }
	Row(Modifier.padding(top = 12.dp, bottom = 8.dp), verticalAlignment = CenterVertically) {
		Text("Vaults", Modifier.weight(1f).semantics { heading() }, style = MaterialTheme.typography.displaySmall)
		Button({ isStarting = true }, Modifier.heightIn(min = 48.dp), shape = RoundedCornerShape(12.dp)) { Text("New vault") }
	}
	status.failure?.let { Wrong(it.text) }
	if (status.isBusy || (status.vaults == null && status.failure == null)) LinearProgressIndicator(Modifier.fillMaxWidth())
	status.vaults?.forEach { VaultCard(it, now, !status.isBusy, server) }
	if (status.vaults?.isEmpty() == true) Small("No vaults yet.")
	Row(verticalAlignment = CenterVertically) {
		Small(status.address.substringAfter("://"), Modifier.weight(1f))
		TextButton({ server.logOut() }) { Text("Log out") }
	}
	if (isStarting) NewVaultDialog(access, allowFiles, folders, connecting, start, forgetFailure, server::newVault) {
		isStarting = false
		forgetFailure()
		server.refresh()
	}
}

/** Starts a vault from a folder of this phone, or makes an invite that does so on another device. */
@Composable
private fun NewVaultDialog(access: Access, allowFiles: () -> Unit, folders: List<Status>, connecting: Connecting, start: (folder: String) -> Unit, forgetFailure: () -> Unit, invite: () -> Result<String>, close: () -> Unit) {
	var isElsewhere by remember { mutableStateOf(false) }
	if (isElsewhere) return InviteDialog("New vault", invite, close)
	var folder by remember { mutableStateOf<String?>(null) }
	var isChoosing by remember { mutableStateOf(false) }
	val before = remember { folders.size }
	LaunchedEffect(folders.size) { if (folders.size > before) close() }
	if (isChoosing) return FolderDialog({ isChoosing = false }) {
		folder = it
		isChoosing = false
		forgetFailure()
	}
	AlertDialog(
		onDismissRequest = close,
		title = { Text("New vault") },
		text = {
			Column(verticalArrangement = spacedBy(12.dp)) {
				val chosen = folder
				when {
					!access.files -> {
						Small("Syncette only touches the folder that you choose next.")
						Action("Let Syncette use your files", isMain = true, press = allowFiles)
					}
					chosen == null -> Action("Choose a folder", isMain = true) { isChoosing = true }
					else -> {
						Row(verticalAlignment = CenterVertically) {
							Text(shortPath(chosen), Modifier.weight(1f), MaterialTheme.colorScheme.onSurface, style = MaterialTheme.typography.titleMedium)
							TextButton({ isChoosing = true }, enabled = !connecting.isBusy) { Text("Change") }
						}
						Action("Start the vault", isMain = true, !connecting.isBusy) { start(chosen) }
					}
				}
				if (connecting.isBusy) LinearProgressIndicator(Modifier.fillMaxWidth())
				connecting.failure?.let { Wrong(it.text) }
				if (!connecting.isBusy) TextButton({ isElsewhere = true }, Modifier.fillMaxWidth()) { Text("Start it on another device") }
			}
		},
		confirmButton = { TextButton(close) { Text("Cancel") } },
	)
}

/** Asks for the server and its password. */
@Composable
fun LogIn(status: ServerStatus, logIn: (address: String, password: String) -> Unit) {
	var typed by rememberSaveable { mutableStateOf<String?>(null) }
	val address = typed ?: status.address.substringAfter("https://")
	// Not kept when Android closes the app for a while.
	var password by remember { mutableStateOf("") }
	val isReady = address.isNotBlank() && password.isNotBlank() && !status.isBusy
	val go = { if (isReady) logIn(address, password) }
	val shape = RoundedCornerShape(12.dp)
	OutlinedTextField(address, { typed = it }, Modifier.fillMaxWidth(), label = { Text("Server") }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Next), singleLine = true, shape = shape)
	OutlinedTextField(
		password, { password = it }, Modifier.fillMaxWidth().semantics { contentType = ContentType.Password }, label = { Text("Password") }, visualTransformation = PasswordVisualTransformation(),
		keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Go), keyboardActions = KeyboardActions { go() }, singleLine = true, shape = shape,
	)
	status.failure?.let { Wrong(it.text) }
	Action("Log in", isMain = true, isReady) { go() }
	if (status.isBusy) LinearProgressIndicator(Modifier.fillMaxWidth())
}

/** The vault with a line to each of its devices, as on the server's page and on the website. */
@Composable
private fun VaultCard(vault: VaultInfo, now: Long, canChange: Boolean, server: Server) {
	var asking by remember { mutableStateOf<Question?>(null) }
	val orange = MaterialTheme.colorScheme.primary
	Surface(Modifier.fillMaxWidth(), RoundedCornerShape(20.dp), MaterialTheme.colorScheme.surfaceContainer, border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant)) {
		Box(Modifier.drawBehind { drawRect(Brush.radialGradient(listOf(orange.copy(alpha = .3f), Color.Transparent), Offset(size.width / 2, 40.dp.toPx()), 190.dp.toPx())) }) {
			Column(Modifier.fillMaxWidth().padding(vertical = 20.dp), horizontalAlignment = CenterHorizontally) {
				Sealed(vault)
				if (vault.devices.isEmpty()) Small("No devices", Modifier.padding(top = 16.dp)) else Devices(vault.devices, now)
			}
			Box(Modifier.align(TopEnd).padding(6.dp)) {
				var isOpen by remember { mutableStateOf(false) }
				IconAction(R.drawable.more, "Change ${vault.name}") { isOpen = canChange }
				DropdownMenu(isOpen, { isOpen = false }, shape = RoundedCornerShape(14.dp), containerColor = MaterialTheme.colorScheme.surfaceContainerHighest) {
					val ask = { question: Question ->
						isOpen = false
						asking = question
					}
					vault.devices.forEach { DropdownMenuItem({ Text("Disconnect ${it.shownName}") }, { ask(Question(it)) }) }
					if (vault.devices.isNotEmpty()) HorizontalDivider(Modifier.padding(horizontal = 12.dp, vertical = 4.dp), color = MaterialTheme.colorScheme.outline.copy(alpha = .5f))
					DropdownMenuItem({ Text("Delete vault", color = MaterialTheme.colorScheme.error) }, { ask(Question(null)) })
				}
			}
		}
	}
	val question = asking ?: return
	val close = { asking = null }
	val device = question.device
	// Only devices have the vault's key.
	val last = if (vault.devices.size == 1) "It is the last device, so nobody can open this vault any more." else null
	when {
		device == null -> Ask("Delete ${vault.name}?", "This cannot be undone.", "Delete", close) { server.delete(vault) }
		device.isThis -> AskToLeave(last, close) { server.disconnect(vault, device) }
		else -> Ask("Disconnect ${device.name}?", last, "Disconnect", close) { server.disconnect(vault, device) }
	}
}

/** Without a device, it is about the whole vault. */
private data class Question(val device: Device?)

private val Device.shownName get() = if (isThis) "this phone" else name

@Composable
fun Ask(title: String, text: String?, yes: String, close: () -> Unit, go: () -> Unit) = AlertDialog(
	onDismissRequest = close,
	title = { Text(title) },
	text = text?.let { { Text(it) } },
	confirmButton = {
		TextButton({
			close()
			go()
		}) { Text(yes, color = MaterialTheme.colorScheme.error) }
	},
	dismissButton = { TextButton(close) { Text("Cancel") } },
)

@Composable
fun AskToLeave(last: String?, close: () -> Unit, leave: () -> Unit) =
	Ask("Disconnect this phone?", last ?: "Your files stay on this phone, but stop syncing.", "Disconnect", close, leave)

/** On the website too, orange with a lock is what an encrypted file looks like. */
@Composable
private fun Sealed(vault: VaultInfo) {
	val ink = MaterialTheme.colorScheme.onPrimary
	Row(
		Modifier.padding(horizontal = 54.dp).width(250.dp).background(MaterialTheme.colorScheme.primary, RoundedCornerShape(14.dp)).padding(horizontal = 14.dp, vertical = 8.dp),
		spacedBy(10.dp), CenterVertically,
	) {
		Icon(painterResource(R.drawable.lock), null, tint = ink)
		Text(vault.name, Modifier.weight(1f).semantics { heading() }, ink, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleMedium)
		Column(horizontalAlignment = End) {
			Text("Vault size", color = ink, style = MaterialTheme.typography.bodySmall)
			Text(sizeOf(vault.bytes), color = ink, style = MaterialTheme.typography.labelLarge)
		}
	}
}

@Composable
private fun Devices(devices: List<Device>, now: Long) = BoxWithConstraints(Modifier.fillMaxWidth(), TopCenter) {
	// With many, they go on past the side.
	val each = (maxWidth / devices.size).coerceIn(104.dp, 150.dp)
	Column(Modifier.horizontalScroll(rememberScrollState())) {
		val (on, off) = MaterialTheme.colorScheme.primary to Color(0xFFC9621C)
		Canvas(Modifier.width(each * devices.size).height(56.dp)) {
			devices.forEachIndexed { n, device ->
				val x = (n + .5f) * each.toPx()
				val start = size.width / 2 + (x - size.width / 2) / 4
				val line = Path().apply {
					moveTo(start, 0f)
					cubicTo(start, size.height / 2, x, size.height / 2, x, size.height - 3.dp.toPx())
				}
				val dots = if (device.isOnline) null else PathEffect.dashPathEffect(floatArrayOf(1f, 7.dp.toPx()))
				drawPath(line, if (device.isOnline) on else off, style = Stroke(2.5.dp.toPx(), cap = StrokeCap.Round, pathEffect = dots))
			}
		}
		Row {
			devices.forEach { device ->
				Column(Modifier.width(each).padding(horizontal = 4.dp), horizontalAlignment = CenterHorizontally) {
					val edge = if (device.isThis) MaterialTheme.colorScheme.primary else Color(0xFF6B6058)
					Canvas(Modifier.size(91.dp, 56.dp)) { shape(device.kind, edge) }
					Text(if (device.isThis) "This phone" else device.name, Modifier.padding(top = 6.dp), if (device.isThis) Color(0xFFFFA766) else Color.Unspecified, textAlign = TextAlign.Center, style = MaterialTheme.typography.labelLarge)
					val (words, mood) = stateOf(device, now)
					val color = when (mood) {
						Mood.GOOD -> Color(0xFF8EEAB3)
						Mood.BUSY -> MaterialTheme.colorScheme.secondary
						Mood.RESTING -> MaterialTheme.colorScheme.onSurfaceVariant
						Mood.WRONG -> MaterialTheme.colorScheme.error
					}
					Text(words, color = color, textAlign = TextAlign.Center, style = MaterialTheme.typography.bodySmall)
				}
			}
		}
	}
}

/** The same drawings as in src/pages.ts, which are 104 by 64 and stand on the bottom. */
private fun DrawScope.shape(kind: String?, edge: Color) = scale(size.width / 104, size.height / 64, Offset.Zero) {
	val line = Stroke(2f, cap = StrokeCap.Round)
	fun box(x: Float, y: Float, width: Float, height: Float, corner: Float, fill: Color = Color(0xFF1E1E1E)) {
		drawRoundRect(fill, Offset(x, y), Size(width, height), CornerRadius(corner))
		drawRoundRect(edge, Offset(x, y), Size(width, height), CornerRadius(corner), line)
	}
	when (kind) {
		"phone" -> {
			box(35f, 1f, 34f, 62f, 8f)
			drawLine(edge, Offset(47f, 7f), Offset(57f, 7f), 2f, StrokeCap.Round)
		}
		"laptop" -> {
			box(11f, 5f, 82f, 52f, 6f)
			drawPath(Path().apply {
				moveTo(1f, 57f)
				lineTo(103f, 57f)
				lineTo(98f, 63f)
				lineTo(6f, 63f)
				close()
			}, edge)
		}
		"desktop" -> {
			box(12f, 1f, 80f, 49f, 5f)
			drawLine(edge, Offset(52f, 50f), Offset(52f, 61f), 4f, StrokeCap.Round)
			drawLine(edge, Offset(36f, 62f), Offset(68f, 62f), 4f, StrokeCap.Round)
		}
		else -> for (y in listOf(4f, 25f, 46f)) {
			box(18f, y, 68f, 17f, 4f, Color(0xFF26211D))
			drawCircle(Color(0xFF58D68D), 2.5f, Offset(28f, y + 8.5f))
			drawCircle(Color(0xFFFF7A1A), 2.5f, Offset(37f, y + 8.5f))
		}
	}
}
