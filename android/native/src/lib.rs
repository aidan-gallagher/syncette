//! What `Native.kt` calls. Each function returns nothing if all went well, or what went wrong.

#![cfg(target_os = "android")]

use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{JClass, JObject, JString, JValue};
use jni::sys::jlong;
use jni::{Env, EnvUnowned, jni_sig, jni_str};
use syncette_engine::{Connection, Controls, Error, Look, Place, Report, Vault, connect};

type JniResult<T> = Result<T, jni::errors::Error>;

/// Steers the `watch` that runs now, if one does.
static CONTROLS: Mutex<Current> = Mutex::new(Current { controls: None, must_stop: false });

struct Current {
	controls: Option<Controls>,
	/// Set if the app wanted to stop before `watch` was ready.
	must_stop: bool,
}

fn current<T>(change: impl FnOnce(&mut Current) -> T) -> T {
	change(&mut CONTROLS.lock().unwrap_or_else(PoisonError::into_inner))
}

/// The app handles these kinds of errors in different ways.
fn explain(result: Result<(), Error>) -> Option<String> {
	let error = result.err()?;
	let kind = match error {
		Error::Offline(_) => "offline",
		Error::Removed => "removed",
		_ => "other",
	};
	Some(format!("{kind}\t{error}"))
}

fn answer<'local>(env: &mut Env<'local>, error: Option<String>) -> JniResult<JString<'local>> {
	error.map_or_else(|| Ok(JString::null()), |error| env.new_string(error))
}

fn place(env: &Env, folder: &JString, state: &JString) -> JniResult<Place> {
	Ok(Place::with_private_state(Path::new(&folder.try_to_string(env)?), Path::new(&state.try_to_string(env)?)))
}

/// Opens the folder, and passes on what happens to `Listener.onReport`.
fn open(env: &mut Env, folder: &JString, state: &JString, listener: &JObject) -> JniResult<Result<Vault, Error>> {
	let place = place(env, folder, state)?;
	let java = env.get_java_vm()?;
	let listener = env.new_global_ref(listener)?;
	Ok(Vault::open(&place, move |report| {
		let kind = match report {
			Report::Connected => "connected",
			Report::Disconnected(_) => "disconnected",
			Report::Finished { in_sync: true, .. } => "finished",
			Report::Finished { in_sync: false, .. } => "unfinished",
			Report::Problem { .. } => "problem",
			_ => "change",
		};
		// Syncing goes on even if the app cannot be told.
		let _ = java.attach_current_thread(|env| -> JniResult<()> {
			let (kind, text) = (env.new_string(kind)?, env.new_string(report.to_string())?);
			env.call_method(&listener, jni_str!("onReport"), jni_sig!((JString, JString) -> void), &[JValue::Object(&kind), JValue::Object(&text)])?;
			Ok(())
		});
	}))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_syncette_Native_init<'local>(mut env: EnvUnowned<'local>, _: JClass<'local>, context: JObject<'local>) {
	env.with_env(|env| rustls_platform_verifier::android::init_with_env(env, context)).resolve::<ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_syncette_Native_connect<'local>(
	mut env: EnvUnowned<'local>,
	_: JClass<'local>,
	folder: JString<'local>,
	state: JString<'local>,
	invite: JString<'local>,
	device: JString<'local>,
) -> JString<'local> {
	env.with_env(|env| -> JniResult<_> {
		let result = connect(&place(env, &folder, &state)?, &invite.try_to_string(env)?, &device.try_to_string(env)?);
		answer(env, explain(result.map(|_| ())))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

/// Makes an invite for one more device. Unlike the others, this returns it after the kind "invite" and a tab if all went well.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_syncette_Native_invite<'local>(mut env: EnvUnowned<'local>, _: JClass<'local>, folder: JString<'local>, state: JString<'local>) -> JString<'local> {
	env.with_env(|env| -> JniResult<_> {
		let text = match Connection::open(&place(env, &folder, &state)?).and_then(|connection| connection.invite()) {
			Ok(invite) => Some(format!("invite\t{invite}")),
			Err(error) => explain(Err(error)),
		};
		answer(env, text)
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

/// Takes this device off the vault's list.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_syncette_Native_leave<'local>(mut env: EnvUnowned<'local>, _: JClass<'local>, folder: JString<'local>, state: JString<'local>) -> JString<'local> {
	env.with_env(|env| -> JniResult<_> {
		let result = Connection::open(&place(env, &folder, &state)?).and_then(|connection| connection.leave());
		answer(env, explain(result))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_syncette_Native_sync<'local>(
	mut env: EnvUnowned<'local>,
	_: JClass<'local>,
	folder: JString<'local>,
	state: JString<'local>,
	listener: JObject<'local>,
) -> JString<'local> {
	env.with_env(|env| -> JniResult<_> {
		let result = open(env, &folder, &state, &listener)?.and_then(|mut vault| vault.sync());
		// Files that could not sync were reported one by one.
		answer(env, explain(result.map(|_| ())))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

/// Returns once `stop` was called and the last changes are sent, or if something goes wrong.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_syncette_Native_watch<'local>(
	mut env: EnvUnowned<'local>,
	_: JClass<'local>,
	folder: JString<'local>,
	state: JString<'local>,
	look_every_ms: jlong,
	listener: JObject<'local>,
) -> JString<'local> {
	env.with_env(|env| -> JniResult<_> {
		let look = Look::Every(Duration::from_millis(look_every_ms.unsigned_abs()));
		let result = open(env, &folder, &state, &listener)?.and_then(|mut vault| {
			current(|current| {
				let controls = vault.controls();
				if current.must_stop {
					controls.stop();
				}
				current.controls = Some(controls);
			});
			vault.watch(look)
		});
		current(|current| (current.controls, current.must_stop) = (None, false));
		answer(env, explain(result))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_syncette_Native_syncNow<'local>(_: EnvUnowned<'local>, _: JClass<'local>) {
	current(|current| current.controls.as_ref().map(Controls::sync_now));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_syncette_Native_stop<'local>(_: EnvUnowned<'local>, _: JClass<'local>) {
	current(|current| {
		current.must_stop = current.controls.is_none();
		current.controls.as_ref().map(Controls::stop)
	});
}
