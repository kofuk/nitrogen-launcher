//! Fixtures shared by the Sway backend tests.
use super::Session;
use anyhow::Result;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    io::{Read, Write},
    os::unix::net::UnixStream,
    sync::mpsc,
    thread,
};
use swayipc::Connection;

/// Fill in the properties that every Sway tree node must have.
pub fn node(properties: Value) -> Value {
    let rect = json!({ "x": 0, "y": 0, "width": 0, "height": 0 });
    let mut node = json!({
        "type": "con", "border": "none", "current_border_width": 0, "layout": "splith",
        "orientation": "horizontal", "rect": rect, "window_rect": rect, "deco_rect": rect,
        "geometry": rect, "urgent": false, "focused": false, "focus": [], "nodes": [],
        "floating_nodes": [], "sticky": false,
    });
    for (key, value) in properties.as_object().unwrap() {
        node[key] = value.clone();
    }
    node
}

pub fn window(id: i64, properties: Value) -> Value {
    let mut window = node(properties);
    window["id"] = json!(id);
    window["pid"] = json!(1);
    window
}

/// A session that has already started on `APP:<number>`.
pub fn session(number: u32, windows: Vec<i64>) -> Session {
    Session {
        workspace: format!("APP:{number}"),
        windows,
        titles: Vec::new(),
        last: 0,
        deadline: None,
        started: true,
        preexisting: HashSet::new(),
    }
}

/// Serve an empty HOME workspace and record the commands sent to Sway.
pub fn fake_sway() -> Result<(Connection, mpsc::Receiver<String>)> {
    let (client, mut server) = UnixStream::pair()?;
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut header = [0; 14];
        while server.read_exact(&mut header).is_ok() {
            let length = u32::from_ne_bytes(header[6..10].try_into().unwrap());
            let mut payload = vec![0; length as usize];
            server.read_exact(&mut payload).unwrap();
            let reply = match header[10] {
                0 => {
                    let _ = tx.send(String::from_utf8(payload).unwrap());
                    json!([{ "success": true }])
                }
                1 => json!([{
                    "id": 1, "num": -1, "name": "HOME", "visible": true, "focused": true,
                    "urgent": false, "rect": { "x": 0, "y": 0, "width": 0, "height": 0 },
                    "output": "TEST",
                }]),
                4 => node(json!({ "id": 0, "type": "root" })),
                kind => panic!("Unexpected IPC message: {kind}"),
            }
            .to_string();
            header[6..10].copy_from_slice(&(reply.len() as u32).to_ne_bytes());
            server.write_all(&header).unwrap();
            server.write_all(reply.as_bytes()).unwrap();
        }
    });
    Ok((client.into(), rx))
}
