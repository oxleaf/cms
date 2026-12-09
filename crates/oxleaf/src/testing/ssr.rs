//! The stub of the page adapter's server-side rendering sidecar, which `ssr_stub` gives an app.

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use serde_json::{Value, json};

/// A stub of the server-side rendering sidecar on a free port of the loopback address: it records the
/// component of every page it is asked to render, and answers with the page object in a script
/// element and an app element that names the component.
///
/// The framework renders through a sidecar on a fixed address, unless the app's `public/hot` file
/// names a Vite dev server, whose SSR endpoint it then posts to. The stub serves that endpoint,
/// and [`point_app_at`](Self::point_app_at) writes the file, so every app has its own stub.
pub(crate) struct SsrStub {
    address: SocketAddr,
    requests: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl SsrStub {
    /// Starts the stub on its own thread.
    ///
    /// # Panics
    ///
    /// Panics when no port of the loopback address can be bound.
    pub(crate) fn start() -> SsrStub {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap_or_else(|error| panic!("the SSR stub cannot bind a port: {error}"));
        let address = listener
            .local_addr()
            .unwrap_or_else(|error| panic!("the SSR stub has no address: {error}"));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::spawn({
            let requests = Arc::clone(&requests);
            let stop = Arc::clone(&stop);
            move || {
                for stream in listener.incoming() {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    if let Ok(stream) = stream {
                        serve(stream, &requests);
                    }
                }
            }
        });
        SsrStub {
            address,
            requests,
            stop,
            thread: Some(thread),
        }
    }

    /// Writes the app's `public/hot` file under its base path, with the stub's origin.
    ///
    /// # Panics
    ///
    /// Panics when the file cannot be written.
    pub(crate) fn point_app_at(&self, base_path: &Path) {
        let public = base_path.join("public");
        std::fs::create_dir_all(&public)
            .and_then(|()| std::fs::write(public.join("hot"), format!("http://{}", self.address)))
            .unwrap_or_else(|error| {
                panic!(
                    "cannot write the hot file of the SSR stub in {}: {error}",
                    public.display()
                )
            });
    }

    /// The components the stub was asked to render, oldest first.
    pub(crate) fn requests(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Drop for SsrStub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the thread from `accept`, so it sees the flag.
        let _ = TcpStream::connect(self.address);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Answers one request on a connection, and closes it.
fn serve(mut stream: TcpStream, requests: &Mutex<Vec<String>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let Some(body) = read_body(&mut stream) else {
        return;
    };
    let page: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let component = page["component"].as_str().unwrap_or_default().to_owned();
    requests
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(component.clone());
    // The page object in a script element, with `</` escaped so the JSON cannot close it.
    let data = page.to_string().replace("</", "<\\/");
    let rendered = json!({
        "head": [],
        "body": format!(
            "<script data-page=\"app\" type=\"application/json\">{data}</script>\
             <div id=\"app\" data-ssr-stub=\"{}\"></div>",
            component.replace(['"', '<', '>', '&'], "")
        ),
    })
    .to_string();
    let response = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{rendered}",
        rendered.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

/// The body of an HTTP/1.1 request with a `Content-Length` header; `None` when the connection
/// closes or stalls first.
fn read_body(stream: &mut TcpStream) -> Option<Vec<u8>> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 8192];
    let head_end = loop {
        if let Some(end) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break end + 4;
        }
        let read = stream.read(&mut chunk).ok().filter(|read| *read > 0)?;
        buffer.extend_from_slice(&chunk[..read]);
    };
    let head = String::from_utf8_lossy(&buffer[..head_end]).into_owned();
    let length = head
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse::<usize>().ok())
        .unwrap_or(0);
    while buffer.len() < head_end + length {
        let read = stream.read(&mut chunk).ok().filter(|read| *read > 0)?;
        buffer.extend_from_slice(&chunk[..read]);
    }
    Some(buffer[head_end..head_end + length].to_vec())
}
