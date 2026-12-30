// SPDX-License-Identifier: GPL-3.0-or-later
//! The functions of `de.wg.amsel.Core` for contacts, see contacts.rs. The listener of `addContact`
//! is a `de.wg.amsel.Pairing`.

use jni::JNIEnv;
use jni::JavaVM;
use jni::objects::{GlobalRef, JObject, JString, JValue};
use jni::sys::{jboolean, jint, jstring};

use crate::contacts::{self, Pairing, STOP};

struct Listener {
    machine: JavaVM,
    object: GlobalRef,
}

impl Listener {
    /// Calls a method with texts and numbers; false if it fails or says no.
    fn ask(&self, ask: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<bool>) -> bool {
        let Ok(mut env) = self.machine.attach_current_thread() else { return false };
        let answer = env.with_local_frame(8, |env| ask(env, self.object.as_obj()));
        if env.exception_check().unwrap_or(true) {
            let _ = env.exception_clear();
            return false;
        }
        answer.unwrap_or(false)
    }
}

impl Pairing for Listener {
    fn link(&self, url: &str) {
        self.ask(|env, app| {
            let url = env.new_string(url)?;
            env.call_method(app, "link", "(Ljava/lang/String;)V", &[JValue::Object(&url)])?;
            Ok(true)
        });
    }

    fn hold(&self, saved: &str, port: u16) -> bool {
        self.ask(|env, app| {
            let saved = env.new_string(saved)?;
            let told = [JValue::Object(&saved), JValue::Int(port.into())];
            env.call_method(app, "hold", "(Ljava/lang/String;I)Z", &told)?.z()
        })
    }

    fn keep(&self) -> bool {
        self.ask(|env, app| env.call_method(app, "keep", "()Z", &[])?.z())
    }
}

fn text(env: &mut JNIEnv, string: &JString) -> String {
    env.get_string(string).map(Into::into).unwrap_or_default()
}

fn answer(env: &JNIEnv, text: Option<String>) -> jstring {
    text.and_then(|text| env.new_string(text).ok()).map_or(std::ptr::null_mut(), JString::into_raw)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_addContact(
    mut env: JNIEnv,
    _: JObject,
    page: JString,
    me: JString,
    name: JString,
    port: jint,
    listener: JObject,
) -> jint {
    let (page, me, name) = (text(&mut env, &page), text(&mut env, &me), text(&mut env, &name));
    let (Ok(machine), Ok(object)) = (env.get_java_vm(), env.new_global_ref(listener)) else {
        return 6;
    };
    let app = Listener { machine, object };
    contacts::add(&page, &me, &name, u16::try_from(port).unwrap_or(0), &STOP, &app)
}

/// Clears or sets the wish to stop adding; cleared before `addContact` is called.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_stopAdding(_: JNIEnv, _: JObject, stop: jboolean) {
    contacts::stop(stop != 0);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_ringContact(
    mut env: JNIEnv,
    _: JObject,
    name: JString,
    saved: JString,
    url: JString,
    body: JString,
) -> jstring {
    let (name, saved) = (text(&mut env, &name), text(&mut env, &saved));
    let (url, body) = (text(&mut env, &url), text(&mut env, &body));
    answer(&env, contacts::ring(&name, &saved, &url, &body).ok())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_contactPage(
    mut env: JNIEnv,
    _: JObject,
    name: JString,
    saved: JString,
) -> jstring {
    let (name, saved) = (text(&mut env, &name), text(&mut env, &saved));
    answer(&env, contacts::page(&name, &saved).ok())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_code(mut env: JNIEnv, _: JObject, link: JString) -> jstring {
    let link = text(&mut env, &link);
    answer(&env, contacts::code(&link))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_nameFits(
    mut env: JNIEnv,
    _: JObject,
    name: JString,
) -> jboolean {
    amsel_core::contact::name_fits(&text(&mut env, &name)).into()
}
