//! Minimal `org.freedesktop.DisplayManager` implementation — what DEs call
//! for "switch user" / "show the login screen". Runs in a background thread
//! of the supervisor; requests are forwarded over a pipe to the
//! single-threaded supervisor, which forks the actual greeters (forking
//! from a thread is unsafe to do directly).

use std::sync::Arc;
use std::time::Duration;

use zbus::blocking::Connection;

/// Called with Some(username) for SwitchToUser, None for SwitchToGreeter.
pub type SwitchRequest = Box<dyn Fn(Option<String>) + Send + Sync>;

const BUS: &str = "org.freedesktop.DisplayManager";
const SEAT_PATH: &str = "/org/freedesktop/DisplayManager/Seat0";
const SEAT_IFACE: &str = "org.freedesktop.DisplayManager.Seat";

struct DisplayManager;

#[zbus::interface(name = "org.freedesktop.DisplayManager")]
impl DisplayManager {
    fn get_seats(&self) -> zbus::fdo::Result<Vec<zbus::zvariant::OwnedObjectPath>> {
        Ok(vec![zbus::zvariant::OwnedObjectPath::try_from(
            SEAT_PATH.to_string(),
        )
        .map_err(|_| zbus::fdo::Error::Failed("bad object path".into()))?])
    }

    fn get_sessions(&self) -> zbus::fdo::Result<Vec<zbus::zvariant::OwnedObjectPath>> {
        // duxdm doesn't track sessions as D-Bus objects.
        Ok(Vec::new())
    }
}

struct Seat0 {
    on_switch: std::sync::Arc<SwitchRequest>,
}

#[zbus::interface(name = "org.freedesktop.DisplayManager.Seat")]
impl Seat0 {
    fn switch_to_greeter(&self) {
        (self.on_switch)(None);
    }

    fn switch_to_user(&self, username: &str) {
        (self.on_switch)(Some(username.to_string()));
    }

    fn get_sessions(&self) -> zbus::fdo::Result<Vec<zbus::zvariant::OwnedObjectPath>> {
        Ok(Vec::new())
    }
}

/// Run the D-Bus server until the connection dies (the process exits).
pub fn serve(on_switch: SwitchRequest) {
    let on_switch = std::sync::Arc::new(on_switch);
    let conn = match Connection::system() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("duxdm: no system D-Bus ({e}) — switch-user unavailable");
            return;
        }
    };
    if let Err(e) = conn.request_name(BUS) {
        eprintln!("duxdm: could not own {BUS}: {e}");
        return;
    }
    let _ = conn
        .object_server()
        .at("/org/freedesktop/DisplayManager", DisplayManager);
    let _ = conn.object_server().at(
        SEAT_PATH,
        Seat0 {
            on_switch: Arc::clone(&on_switch),
        },
    );
    // The zbus executor dispatches messages in the background; this thread
    // just keeps the connection alive until the bus kicks us out.
    loop {
        if conn.is_closed() {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Client side: `duxdm --switch-greeter [user]`. Returns a process exit code.
pub fn request_switch(username: Option<&str>) -> i32 {
    let conn = match Connection::system() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("duxdm: cannot reach the display manager: {e}");
            return 1;
        }
    };
    let res = if let Some(u) = username {
        conn.call_method(Some(BUS), SEAT_PATH, Some(SEAT_IFACE), "SwitchToUser", &(u,))
    } else {
        conn.call_method(
            Some(BUS),
            SEAT_PATH,
            Some(SEAT_IFACE),
            "SwitchToGreeter",
            &(),
        )
    };
    match res {
        Ok(_) => 0,
        Err(e) => {
            eprintln!("duxdm: switch request failed (is duxdm running?): {e}");
            1
        }
    }
}
