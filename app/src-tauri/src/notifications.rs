//! Native macOS notifications through `UNUserNotificationCenter`.
//!
//! Using `UNUserNotificationCenter` directly avoids `tauri-plugin-notification`'s macOS backend
//! (`mac-notification-sys`), which spawns a waiting thread and a 0.5 s main-thread `NSTimer` per
//! notification and never ends them on dismissal. Here one delegate stays registered for the whole
//! run to handle clicks and foreground display, and nothing is kept per notification.

pub use imp::{init, permission, request_permission, show};

#[cfg(target_os = "macos")]
mod imp {
    use std::{
        ptr::NonNull,
        sync::{OnceLock, mpsc},
        time::Duration,
    };

    use block2::{DynBlock, RcBlock};
    use objc2::{
        AnyThread, DefinedClass, define_class, msg_send,
        rc::Retained,
        runtime::{Bool, ProtocolObject},
    };
    use objc2_foundation::{NSBundle, NSError, NSObject, NSObjectProtocol, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent,
        UNNotification, UNNotificationDefaultActionIdentifier, UNNotificationPresentationOptions,
        UNNotificationRequest, UNNotificationResponse, UNNotificationSettings, UNNotificationSound,
        UNUserNotificationCenter, UNUserNotificationCenterDelegate,
    };

    struct DelegateIvars {
        on_click: Box<dyn Fn(i32) + Send + Sync>,
    }

    define_class!(
        // SAFETY: `NSObject` has no subclassing requirements and `NotificationDelegate` does not
        // implement `Drop`.
        #[unsafe(super(NSObject))]
        #[ivars = DelegateIvars]
        struct NotificationDelegate;

        // SAFETY: `NSObject` already conforms to `NSObjectProtocol`.
        unsafe impl NSObjectProtocol for NotificationDelegate {}

        // SAFETY: The selector names and parameter/return types below match Apple's
        // `UNUserNotificationCenterDelegate` protocol.
        unsafe impl UNUserNotificationCenterDelegate for NotificationDelegate {
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present_notification(
                &self,
                _center: &UNUserNotificationCenter,
                _notification: &UNNotification,
                completion_handler: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
            ) {
                let options = UNNotificationPresentationOptions::Banner
                    | UNNotificationPresentationOptions::List
                    | UNNotificationPresentationOptions::Sound;
                completion_handler.call((options,));
            }

            #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
            fn did_receive_notification_response(
                &self,
                _center: &UNUserNotificationCenter,
                response: &UNNotificationResponse,
                completion_handler: &DynBlock<dyn Fn()>,
            ) {
                // SAFETY: `UNNotificationDefaultActionIdentifier` is a static framework string,
                // and `response` is valid for the duration of this delegate callback.
                let clicked_id = unsafe {
                    if &*response.actionIdentifier() == UNNotificationDefaultActionIdentifier {
                        response
                            .notification()
                            .request()
                            .identifier()
                            .to_string()
                            .parse::<i32>()
                            .ok()
                    } else {
                        None
                    }
                };
                if let Some(id) = clicked_id {
                    (self.ivars().on_click)(id);
                }
                completion_handler.call(());
            }
        }
    );

    impl NotificationDelegate {
        fn new(on_click: impl Fn(i32) + Send + Sync + 'static) -> Retained<Self> {
            let this = Self::alloc().set_ivars(DelegateIvars {
                on_click: Box::new(on_click),
            });
            // SAFETY: `this` is freshly allocated with its ivars initialized, and `NSObject`'s
            // `init` is valid to call via `super`.
            unsafe { msg_send![super(this), init] }
        }
    }

    static DELEGATE: OnceLock<Retained<NotificationDelegate>> = OnceLock::new();

    /// `UNUserNotificationCenter::currentNotificationCenter` throws an Objective-C exception when
    /// the process is not running from an `.app` bundle (such as `cargo run` or `cargo tauri dev`).
    fn available() -> bool {
        static AVAILABLE: OnceLock<bool> = OnceLock::new();
        *AVAILABLE.get_or_init(|| {
            let bundle = NSBundle::mainBundle();
            bundle.bundleIdentifier().is_some_and(|id| !id.is_empty())
                && bundle.bundlePath().to_string().ends_with(".app")
        })
    }

    fn status_word(status: UNAuthorizationStatus) -> &'static str {
        match status {
            UNAuthorizationStatus::Authorized
            | UNAuthorizationStatus::Provisional
            | UNAuthorizationStatus::Ephemeral => "granted",
            UNAuthorizationStatus::Denied => "denied",
            // Covers `NotDetermined` and any future status.
            _ => "default",
        }
    }

    /// Installs the single `UNUserNotificationCenter` delegate for the whole run. Must be called
    /// once at startup before any notification is posted.
    pub fn init(on_click: impl Fn(i32) + Send + Sync + 'static) {
        if !available() {
            return;
        }
        let delegate = DELEGATE.get_or_init(|| NotificationDelegate::new(on_click));
        // `DELEGATE` keeps the delegate alive for the whole run: the center holds it weakly.
        let center = UNUserNotificationCenter::currentNotificationCenter();
        center.setDelegate(Some(ProtocolObject::from_ref(&**delegate)));
    }

    /// Reads the current authorization state from Notification Center. Safe to call on the main
    /// thread because the completion handler runs on a background queue.
    pub fn permission() -> &'static str {
        if !available() {
            return "denied";
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let block = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
            // SAFETY: `UNUserNotificationCenter` passes a valid non-null `UNNotificationSettings`
            // pointer for the duration of the completion handler.
            let status = unsafe { settings.as_ref().authorizationStatus() };
            let _ = tx.try_send(status_word(status));
        });
        let center = UNUserNotificationCenter::currentNotificationCenter();
        center.getNotificationSettingsWithCompletionHandler(&block);
        rx.recv_timeout(Duration::from_secs(2)).unwrap_or("default")
    }

    /// Requests alert and sound authorization, waits for the user's answer, and returns the
    /// resulting permission state. Must be called off the main thread.
    pub fn request_permission() -> &'static str {
        if !available() {
            return "denied";
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let block = RcBlock::new(move |granted: Bool, error: *mut NSError| {
            if !error.is_null() {
                // SAFETY: Non-null `error` passed by `UNUserNotificationCenter` is a valid
                // `NSError` for the duration of the completion handler.
                let err = unsafe { &*error };
                eprintln!("notification permission: {err}");
            }
            let _ = tx.try_send(granted.as_bool());
        });
        let options = UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound;
        let center = UNUserNotificationCenter::currentNotificationCenter();
        center.requestAuthorizationWithOptions_completionHandler(options, &block);
        // The answer itself, not a settings read after it: right after the person allows it,
        // the settings can still report the status from before.
        // No time limit: the prompt stays up until the person answers, and this runs off the main thread.
        match rx.recv() {
            Ok(true) => "granted",
            _ => permission(),
        }
    }

    /// Posts a notification and waits briefly for the center to take it, so a refusal (the
    /// person blocked the app in System Settings) comes back as an error. Nothing is kept per
    /// notification once it is posted.
    pub fn show(id: i32, title: &str, body: &str) -> Result<(), String> {
        if !available() {
            return Err("notifications need the app bundle".into());
        }
        let identifier = NSString::from_str(&id.to_string());
        let title = NSString::from_str(title);
        let body = NSString::from_str(body);
        let (tx, rx) = mpsc::sync_channel(1);
        let block = RcBlock::new(move |error: *mut NSError| {
            let result = if error.is_null() {
                Ok(())
            } else {
                // SAFETY: Non-null `error` passed by `UNUserNotificationCenter` is a valid
                // `NSError` for the duration of the completion handler.
                Err(unsafe { &*error }.localizedDescription().to_string())
            };
            let _ = tx.try_send(result);
        });
        let content = UNMutableNotificationContent::new();
        content.setTitle(&title);
        content.setBody(&body);
        let sound = UNNotificationSound::defaultSound();
        content.setSound(Some(&sound));
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &identifier,
            &content,
            None,
        );
        let center = UNUserNotificationCenter::currentNotificationCenter();
        center.addNotificationRequest_withCompletionHandler(&request, Some(&block));
        // No answer in time is taken as shown: the request is already with the center.
        rx.recv_timeout(Duration::from_secs(2)).unwrap_or(Ok(()))
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    pub fn init(_on_click: impl Fn(i32) + Send + Sync + 'static) {}

    pub fn permission() -> &'static str {
        "denied"
    }

    pub fn request_permission() -> &'static str {
        "denied"
    }

    pub fn show(_id: i32, _title: &str, _body: &str) -> Result<(), String> {
        Err("notifications are only supported on macOS".into())
    }
}
