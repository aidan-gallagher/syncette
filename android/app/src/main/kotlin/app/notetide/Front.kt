package app.notetide

/** Works out whether one of the chosen apps is in use, from what Android says about windows and the screen. */
class Front {
	private var app: String? = null
	private var isAwake = true

	fun isOpen(apps: Set<String>): Boolean = isAwake && app in apps

	/** `ignored` are apps that appear on top of others, such as the keyboard. */
	fun windowChanged(shown: String, ignored: Set<String>) {
		if (shown !in ignored) app = shown
	}

	fun screenOff() {
		isAwake = false
	}

	/** Android does not say which app is in front after unlocking. It is the one from before. */
	fun unlocked() {
		isAwake = true
	}
}

/** Decides when to stay connected. Everything here happens on one thread. */
class Connection(private val start: () -> Unit, private val stop: () -> Unit) {
	private var isWanted = false
	private var isStopping = false
	var isRunning = false
		private set

	fun opened() {
		isWanted = true
		if (!isRunning) begin()
	}

	fun closed() {
		isWanted = false
	}

	/** Some time after closing, when the app should have saved. */
	fun finish() {
		if (isWanted || !isRunning || isStopping) return
		isStopping = true
		stop()
	}

	/** The connection ended, because it was stopped or because it failed. */
	fun ended(canGoOn: Boolean) {
		isRunning = false
		isStopping = false
		// The app was opened again while the last sync was running.
		if (isWanted && canGoOn) begin()
	}

	private fun begin() {
		isRunning = true
		start()
	}
}
