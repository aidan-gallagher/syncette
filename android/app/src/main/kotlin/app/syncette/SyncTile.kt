package app.syncette

import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

/** The button in Android's quick settings. */
class SyncTile : TileService() {
	private var scope: CoroutineScope? = null

	override fun onStartListening() {
		scope?.cancel()
		scope = CoroutineScope(Dispatchers.Main + Job()).apply { launch { syncette.sync.folders.collect { show(together(it)) } } }
	}

	override fun onStopListening() {
		scope?.cancel()
	}

	override fun onClick() = syncette.sync.syncNow()

	private fun show(status: Status?) {
		val tile = qsTile ?: return
		tile.state = when {
			status == null -> Tile.STATE_UNAVAILABLE
			status.isBusy || status.isLive -> Tile.STATE_ACTIVE
			else -> Tile.STATE_INACTIVE
		}
		tile.subtitle = headline(status, System.currentTimeMillis())
		tile.updateTile()
	}
}
