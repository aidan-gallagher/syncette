//! What `Native.kt` calls. Each function returns nothing if all went well, or what went wrong. Those that are asked for something return it after the kind "ok" and a tab.

#![cfg(target_os = "android")]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{JClass, JObject, JString, JValue};
use jni::sys::jlong;
use jni::{Env, EnvUnowned, jni_sig, jni_str};
use syncette_engine::{Connection, Controls, Error, Look, Owner, Place, Report, Vault, connect};

type JniResult<T> = Result<T, jni::errors::Error>;

/// Steers each `watch` that runs now, by where its state is. Without controls, the app wanted to stop before `watch` was ready.
static WATCHES: Mutex<BTreeMap<String, Option<Controls>>> = Mutex::new(BTreeMap::new());

fn watches() -> MutexGuard<'static, BTreeMap<String, Option<Controls>>> {
	WATCHES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The app handles these kinds of errors in different ways.
fn explain(result: Result<(), Error>) -> Option<String> {
	let error = result.err()?;
	let kind = match error {
		Error::Offline(_) => "offline",
		Error::Removed => "removed",
		Error::LoggedOut => "logged_out",
		_ => "other",
	};
	Some(format!("{kind}\t{error}"))
}

fn answer<'local>(env: &mut Env<'local>, error: Option<String>) -> JniResult<JString<'local>> {
	error.map_or_else(|| Ok(JString::null()), |error| env.new_string(error))
}

fn found(result: Result<String, Error>) -> Option<String> {
	result.map_or_else(|error| explain(Err(error)), |found| Some(format!("ok\t{found}")))
}

fn owner(env: &Env, server: &JString, token: &JString) -> JniResult<Owner> {
	Ok(Owner::new(server.try_to_string(env)?, token.try_to_string(env)?))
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

/// Makes an invite for one more device.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_syncette_Native_invite<'local>(mut env: EnvUnowned<'local>, _: JClass<'local>, folder: JString<'local>, state: JString<'local>) -> JString<'local> {
	env.with_env(|env| -> JniResult<_> {
		let result = Connection::open(&place(env, &folder, &state)?).and_then(|connection| connection.invite());
		answer(env, found(result))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

/// Returns the server's address, and the IDs of the vault and of this device, with tabs in between.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_syncette_Native_here<'local>(mut env: EnvUnowned<'local>, _: JClass<'local>, folder: JString<'local>, state: JString<'local>) -> JString<'local> {
	env.with_env(|env| -> JniResult<_> {
		let result = Connection::open(&place(env, &folder, &state)?);
		answer(env, found(result.map(|connection| [connection.server(), connection.vault(), connection.device()].join("\t"))))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

/// Returns the server's address and a token, with a tab in between.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_syncette_Native_logIn<'local>(mut env: EnvUnowned<'local>, _: JClass<'local>, server: JString<'local>, password: JString<'local>) -> JString<'local> {
	env.with_env(|env| -> JniResult<_> {
		let result = Owner::login(&server.try_to_string(env)?, &password.try_to_string(env)?);
		answer(env, found(result.map(|owner| format!("{}\t{}", owner.server(), owner.token()))))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

/// Returns every vault with its devices, as JSON.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_syncette_Native_vaults<'local>(mut env: EnvUnowned<'local>, _: JClass<'local>, server: JString<'local>, token: JString<'local>) -> JString<'local> {
	env.with_env(|env| -> JniResult<_> {
		let result = owner(env, &server, &token)?.vaults();
		answer(env, found(result.map(|vaults| serde_json::to_string(&vaults).expect("plain values"))))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

/// Returns an invite that starts a vault.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_syncette_Native_newVault<'local>(mut env: EnvUnowned<'local>, _: JClass<'local>, server: JString<'local>, token: JString<'local>) -> JString<'local> {
	env.with_env(|env| -> JniResult<_> {
		let result = owner(env, &server, &token)?.new_vault();
		answer(env, found(result))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_syncette_Native_disconnect<'local>(
	mut env: EnvUnowned<'local>,
	_: JClass<'local>,
	server: JString<'local>,
	token: JString<'local>,
	vault: JString<'local>,
	device: JString<'local>,
) -> JString<'local> {
	env.with_env(|env| -> JniResult<_> {
		let result = owner(env, &server, &token)?.disconnect(&vault.try_to_string(env)?, &device.try_to_string(env)?);
		answer(env, explain(result))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

/// Deletes a vault from the server, for good.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_syncette_Native_delete<'local>(
	mut env: EnvUnowned<'local>,
	_: JClass<'local>,
	server: JString<'local>,
	token: JString<'local>,
	vault: JString<'local>,
) -> JString<'local> {
	env.with_env(|env| -> JniResult<_> {
		let result = owner(env, &server, &token)?.delete(&vault.try_to_string(env)?);
		answer(env, explain(result))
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
		let id = state.try_to_string(env)?;
		let result = open(env, &folder, &state, &listener)?.and_then(|mut vault| {
			let controls = vault.controls();
			if let Some(None) = watches().insert(id.clone(), Some(controls.clone())) {
				controls.stop();
			}
			vault.watch(look)
		});
		watches().remove(&id);
		answer(env, explain(result))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_syncette_Native_syncNow<'local>(mut env: EnvUnowned<'local>, _: JClass<'local>, state: JString<'local>) {
	env.with_env(|env| -> JniResult<_> {
		if let Some(Some(controls)) = watches().get(&state.try_to_string(env)?) {
			controls.sync_now();
		}
		Ok(())
	})
	.resolve::<ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_syncette_Native_stop<'local>(mut env: EnvUnowned<'local>, _: JClass<'local>, state: JString<'local>) {
	env.with_env(|env| -> JniResult<_> {
		if let Some(controls) = watches().entry(state.try_to_string(env)?).or_default() {
			controls.stop();
		}
		Ok(())
	})
	.resolve::<ThrowRuntimeExAndDefault>();
}
