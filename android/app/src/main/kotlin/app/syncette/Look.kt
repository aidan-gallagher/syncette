package app.syncette

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement.spacedBy
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarDefaults
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Alignment.Companion.CenterVertically
import androidx.compose.ui.Alignment.Companion.TopCenter
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp

// The colours of the website, in site/src/styles/site.css. Magenta is only for warnings.
private val Page = Color(0xFF0A0908)
private val Panel = Color(0xFF171513)
private val Line = Color(0xFF322D29)
private val Ink = Color(0xFFF6F3F0)
private val Quiet = Color(0xFFACA49D)
private val Orange = Color(0xFFFF7A1A)
private val Amber = Color(0xFFFFB566)
private val Warning = Color(0xFFF39BCB)
private val OnOrange = Color(0xFF111111)

private val Colors = darkColorScheme(
	primary = Orange, onPrimary = OnOrange,
	secondary = Amber, onSecondary = OnOrange, secondaryContainer = Line,
	background = Page, onBackground = Ink,
	surface = Page, onSurface = Ink, onSurfaceVariant = Quiet,
	surfaceContainer = Panel, surfaceContainerHigh = Panel, surfaceContainerHighest = Line,
	outline = Color(0xFF7F766E), outlineVariant = Line,
	error = Warning, onError = OnOrange,
)

@OptIn(ExperimentalTextApi::class)
private fun family(file: Int, vararg weights: Int) =
	FontFamily(weights.map { Font(file, FontWeight(it), variationSettings = FontVariation.Settings(FontVariation.weight(it))) })

private val Title = family(R.font.title, 700)
private val Words = family(R.font.text, 400, 650)

private fun title(size: Int, spacing: Double) = TextStyle(fontFamily = Title, fontWeight = FontWeight.Bold, fontSize = size.sp, lineHeight = 1.1.em, letterSpacing = spacing.em)
private fun words(size: Int, weight: Int = 400) = TextStyle(fontFamily = Words, fontWeight = FontWeight(weight), fontSize = size.sp, lineHeight = 1.45.em)

private val Type = Typography(
	displaySmall = title(42, -.04),
	headlineSmall = title(24, -.02),
	titleLarge = title(22, -.02),
	titleMedium = title(19, -.015),
	bodyLarge = words(17),
	bodyMedium = words(15),
	bodySmall = words(13),
	labelLarge = words(16, 650),
	labelMedium = words(14, 650),
)

private val Corners = RoundedCornerShape(20.dp)
private val ButtonCorners = RoundedCornerShape(12.dp)

@Composable
fun SyncetteTheme(content: @Composable () -> Unit) = MaterialTheme(Colors, typography = Type, content = content)

/** A screen with a bar at the top, and a glow behind what matters most. */
@Composable
fun Screen(glow: Color = Orange, top: @Composable RowScope.() -> Unit = { Name() }, content: @Composable ColumnScope.() -> Unit) = Surface(Modifier.fillMaxSize()) {
	val light by animateColorAsState(glow, tween(600))
	val scroll = rememberScrollState()
	Box(
		Modifier.fillMaxSize().drawBehind {
			val center = Offset(size.width / 2, 210.dp.toPx() - scroll.value)
			drawRect(Brush.radialGradient(listOf(light.copy(alpha = .2f), light.copy(alpha = .07f), Color.Transparent), center, 330.dp.toPx()))
		},
		contentAlignment = TopCenter,
	) {
		Column(Modifier.statusBarsPadding().verticalScroll(scroll).safeDrawingPadding().widthIn(max = 600.dp).padding(horizontal = 20.dp).padding(top = 12.dp, bottom = 32.dp), spacedBy(12.dp)) {
			Row(Modifier.heightIn(min = 48.dp), verticalAlignment = CenterVertically, horizontalArrangement = spacedBy(8.dp), content = top)
			content()
		}
	}
}

/** The logo with the name, which pushes what comes next to the other side. */
@Composable
fun RowScope.Name() {
	Canvas(Modifier.size(32.dp)) { logo(Orange, Amber) }
	Text("Syncette", Modifier.weight(1f), style = MaterialTheme.typography.titleLarge)
}

@Composable
fun IconAction(icon: Int, name: String, press: () -> Unit) = IconButton(press) { Icon(painterResource(icon), name) }

/** For what people look for, and an icon alone would hide. */
@Composable
fun NamedAction(icon: Int, name: String, press: () -> Unit) =
	OutlinedButton(press, shape = RoundedCornerShape(50), contentPadding = PaddingValues(start = 12.dp, end = 16.dp), border = BorderStroke(1.dp, Line)) {
		Icon(painterResource(icon), null, Modifier.size(22.dp), Orange)
		Text(name, Modifier.padding(start = 8.dp), Ink)
	}

/** The two sides of the app, at the bottom. */
enum class Tab(val icon: Int, val words: String) {
	PHONE(R.drawable.phone, "This phone"),
	SERVER(R.drawable.server, "Server"),
}

@Composable
private fun Tabs(chosen: Tab, choose: (Tab) -> Unit) = NavigationBar(containerColor = Panel) {
	val colors = NavigationBarItemDefaults.colors(selectedIconColor = OnOrange, selectedTextColor = Ink, indicatorColor = Orange, unselectedIconColor = Quiet, unselectedTextColor = Quiet)
	Tab.entries.forEach { NavigationBarItem(it == chosen, { choose(it) }, { Icon(painterResource(it.icon), null) }, label = { Text(it.words) }, colors = colors) }
}

/** What is on each side stays as it was while the other one shows. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun Sides(tab: Tab, choose: (Tab) -> Unit, content: @Composable (Tab) -> Unit) = Column(Modifier.fillMaxSize().background(Page)) {
	val kept = rememberSaveableStateHolder()
	// A keyboard needs the room.
	val isTyping = WindowInsets.isImeVisible
	Box(Modifier.weight(1f).consumeWindowInsets(if (isTyping) WindowInsets() else NavigationBarDefaults.windowInsets.only(WindowInsetsSides.Bottom))) {
		kept.SaveableStateProvider(tab) { content(tab) }
	}
	if (!isTyping) Tabs(tab, choose)
}

/** A box with a thin edge. */
@Composable
fun Panel(modifier: Modifier = Modifier, edge: Color = Line, content: @Composable ColumnScope.() -> Unit) =
	Surface(modifier.fillMaxWidth(), Corners, Panel, border = BorderStroke(1.dp, edge)) {
		Column(Modifier.padding(20.dp), spacedBy(12.dp), content = content)
	}

/** The name of a group of things below it. */
@Composable
fun Heading(text: String) = Text(text, Modifier.padding(top = 24.dp).semantics { heading() }, style = MaterialTheme.typography.headlineSmall)

@Composable
fun Small(text: String, modifier: Modifier = Modifier) = Text(text, modifier, MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)

@Composable
fun Wrong(text: String, modifier: Modifier = Modifier) = Text(text, modifier, MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)

/** Orange if it `isMain`: the one thing to do next. */
@Composable
fun Action(text: String, isMain: Boolean, enabled: Boolean = true, press: () -> Unit) {
	val size = Modifier.fillMaxWidth().heightIn(min = 52.dp)
	if (isMain) Button(press, size, enabled, ButtonCorners) { Text(text) }
	else OutlinedButton(press, size, enabled, ButtonCorners, border = BorderStroke(1.dp, Line)) { Text(text, color = if (enabled) Ink else Color.Unspecified) }
}

enum class Mood { GOOD, BUSY, RESTING, WRONG }

fun glow(mood: Mood) = when (mood) {
	Mood.WRONG -> Warning
	Mood.RESTING -> Quiet
	else -> Orange
}

/** The logo in a ring, which shows how things are. Both turn while files sync. */
@Composable
fun Emblem(mood: Mood, modifier: Modifier = Modifier) {
	val color by animateColorAsState(glow(mood), tween(600))
	val second by animateColorAsState(if (mood == Mood.GOOD || mood == Mood.BUSY) Amber else glow(mood), tween(600))
	// Only then, because an animation that never ends uses battery.
	val turning = if (mood == Mood.BUSY) rememberInfiniteTransition() else null
	val ring = turning?.animateFloat(0f, 360f, infiniteRepeatable(tween(1400, easing = LinearEasing)))
	val turn = turning?.animateFloat(0f, 360f, infiniteRepeatable(tween(2800, easing = FastOutSlowInEasing)))
	Canvas(modifier.size(148.dp)) {
		val line = 3.dp.toPx()
		drawCircle(Brush.radialGradient(listOf(color.copy(alpha = .32f), Color.Transparent), radius = size.width * .75f), size.width * .75f)
		drawCircle(Page, size.width / 2)
		when (mood) {
			Mood.BUSY -> {
				drawCircle(Line, size.width / 2, style = Stroke(line))
				rotate(ring?.value ?: 0f) { drawArc(Brush.sweepGradient(listOf(Color.Transparent, color)), 100f, 250f, false, style = Stroke(line, cap = StrokeCap.Round)) }
			}
			Mood.RESTING -> drawCircle(color, size.width / 2, style = Stroke(line, cap = StrokeCap.Round, pathEffect = PathEffect.dashPathEffect(floatArrayOf(1f, 9.dp.toPx()))))
			else -> drawCircle(color, size.width / 2, style = Stroke(line))
		}
		val inner = size.width * .22f
		withTransform({
			inset(inner, inner, inner, inner)
			rotate(turn?.value ?: 0f)
		}) { logo(color, second) }
	}
}

// The same drawing as site/public/logo.svg.
private val Upper = PathParser().parsePathString("M45 17.5C42.5 11.5 37.5 9 32 9C24.5 9 19 13.5 19 20C19 27.24 24.73 29.57 30.27 31.42").toPath()
private val Lower = PathParser().parsePathString("M33.73 32.58C39.27 34.43 45 36.76 45 44C45 50.5 39.5 55 32 55C26.5 55 21.5 52.5 19 46.5").toPath()

/** Fills the space there is. */
private fun DrawScope.logo(upper: Color, lower: Color) = withTransform({ scale(size.width / 64, size.height / 64, Offset.Zero) }) {
	drawPath(Upper, upper, style = Stroke(10f))
	drawPath(Lower, lower, style = Stroke(10f))
	drawCircle(upper, 5f, Offset(45f, 17.5f))
	drawCircle(lower, 5f, Offset(19f, 46.5f))
}

/** Has the number of a step, or a check mark once it is done. `change` goes back to what was done. */
@Composable
fun Step(number: Int, title: String, isDone: Boolean, change: (() -> Unit)? = null, content: @Composable ColumnScope.() -> Unit) = Panel {
	Row(verticalAlignment = CenterVertically, horizontalArrangement = spacedBy(14.dp)) {
		if (isDone) Box(Modifier.size(28.dp).background(Orange, RoundedCornerShape(50))) {
			Canvas(Modifier.size(28.dp)) {
				val stroke = 2.5.dp.toPx()
				drawLine(OnOrange, Offset(size.width * .29f, size.height * .52f), Offset(size.width * .44f, size.height * .67f), stroke, StrokeCap.Round)
				drawLine(OnOrange, Offset(size.width * .44f, size.height * .67f), Offset(size.width * .72f, size.height * .36f), stroke, StrokeCap.Round)
			}
		}
		else Text("$number", color = Orange, style = MaterialTheme.typography.displaySmall)
		Text(title, Modifier.weight(1f).semantics { heading() }, style = MaterialTheme.typography.titleMedium)
		change?.let { TextButton(it) { Text("Change") } }
	}
	content()
}
