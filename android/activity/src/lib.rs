//! Local adapter for robius-file-picker. android-activity 0.6.2 stores the
//! Application in ndk-context, while the document picker needs an Activity.
#![cfg(target_os = "android")]
use android_activity::AndroidApp;
use jni::{
    errors::{Error, Result},
    objects::{GlobalRef, JObject},
    JNIEnv, JavaVM,
};
use std::sync::{Mutex, OnceLock};

static VM: OnceLock<JavaVM> = OnceLock::new();
static ACTIVITY: Mutex<Option<GlobalRef>> = Mutex::new(None);

pub struct Session(GlobalRef);
impl Drop for Session {
    fn drop(&mut self) {
        let mut current = ACTIVITY.lock().unwrap();
        if current
            .as_ref()
            .is_some_and(|a| a.as_obj().as_raw() == self.0.as_obj().as_raw())
        {
            *current = None;
        }
    }
}

pub fn bind(app: &AndroidApp) -> Result<Session> {
    // SAFETY: both pointers are borrowed from the current AndroidApp.
    // We only retain a fresh JNI global reference, released with Session.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast())? };
    let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
    let env = VM.get_or_init(|| vm).attach_current_thread()?;
    let global = env.new_global_ref(&activity)?;
    *ACTIVITY.lock().unwrap() = Some(global.clone());
    Ok(Session(global))
}

pub fn with_activity<R>(callback: impl FnOnce(&mut JNIEnv<'_>, &JObject<'_>) -> R) -> Result<R> {
    let activity = ACTIVITY
        .lock()
        .unwrap()
        .clone()
        .ok_or(Error::NullPtr("Activity"))?;
    let mut env = VM
        .get()
        .ok_or(Error::NullPtr("JavaVM"))?
        .attach_current_thread()?;
    env.with_local_frame(64, |env| Ok(callback(env, activity.as_obj())))
}
