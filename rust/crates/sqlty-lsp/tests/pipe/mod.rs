use std::io::{self, BufReader};
use std::path::Path;
use std::thread::JoinHandle;

use lsp_server::{Connection, Message};
use sqlty_lsp::{serve, Settings, Workspace};

/// A server started with `open` and the client's end of its framed standard streams.
pub fn connect<W, F>(open: F) -> (Connection, JoinHandle<Result<(), String>>)
where
    W: Workspace,
    F: FnMut(&Path, &Settings) -> Result<W, String> + Send + 'static,
{
    let (sender, outgoing) = crossbeam_channel::unbounded::<Message>();
    let (incoming, receiver) = crossbeam_channel::unbounded();
    let server = std::thread::spawn(move || {
        let (input, mut to_server) = io::pipe().map_err(|error| error.to_string())?;
        let (from_server, output) = io::pipe().map_err(|error| error.to_string())?;
        std::thread::spawn(move || {
            outgoing
                .iter()
                .try_for_each(|message| message.write(&mut to_server))
        });
        std::thread::spawn(move || {
            let mut from_server = BufReader::new(from_server);
            while let Ok(Some(message)) = Message::read(&mut from_server) {
                if incoming.send(message).is_err() {
                    break;
                }
            }
        });
        serve(BufReader::new(input), output, open).map_err(|error| error.to_string())
    });
    (Connection { sender, receiver }, server)
}
