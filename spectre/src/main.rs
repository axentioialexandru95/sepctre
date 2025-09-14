use std::{collections::HashMap, fs, path::{PathBuf}, sync::Arc};

use serde::Deserialize;
use tokio::{io::{AsyncBufReadExt, BufReader}, net::{TcpListener, TcpStream}, sync::Mutex};
use tokio_tungstenite::tungstenite::protocol::Message as WsMessage;
use tokio_tungstenite::accept_async as ws_accept;
use futures_util::{StreamExt, SinkExt};
use tower_lsp::{
    jsonrpc::Result as RpcResult,
    lsp_types::{self as lsp, Diagnostic, DiagnosticSeverity, Position, Range, Url},
    Client, LanguageServer, LspService, Server,
};

#[derive(Debug, Clone, Deserialize)]
struct LogEvent {
    #[serde(default)]
    level: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    line: Option<u32>,
    #[serde(default)]
    column: Option<u32>,
}

#[derive(Default)]
struct State {
    diags: HashMap<Url, Vec<Diagnostic>>,
    root_uri: Option<Url>,
}

#[derive(Clone)]
struct Backend {
    client: Client,
    state: Arc<Mutex<State>>,
    diag_cap: usize,
    host: String,
    port: u16,
    ws_port: u16,
}

impl Backend {
    fn new(client: Client, diag_cap: usize, host: String, port: u16, ws_port: u16) -> Self {
        Self { client, state: Arc::new(Mutex::new(State::default())), diag_cap, host, port, ws_port }
    }
}

#[tower_lsp::async_trait]
impl LanguageServer for Backend {
    async fn initialize(&self, params: tower_lsp::lsp_types::InitializeParams) -> RpcResult<lsp::InitializeResult> {
        {
            let mut st = self.state.lock().await;
            st.root_uri = params.root_uri.clone();
        }
        let capabilities = lsp::ServerCapabilities {
            text_document_sync: Some(lsp::TextDocumentSyncCapability::Kind(lsp::TextDocumentSyncKind::NONE)),
            execute_command_provider: Some(lsp::ExecuteCommandOptions {
                commands: vec![
                    "spectre.clearAll".into(),
                    "spectre.clearFile".into(),
                    "spectre.enableNextjs".into(),
                    "spectre.disableNextjs".into(),
                ],
                ..Default::default()
            }),
            ..Default::default()
        };
        Ok(lsp::InitializeResult { capabilities, server_info: Some(lsp::ServerInfo { name: "spectre".into(), version: None }) })
    }

    async fn initialized(&self, _: tower_lsp::lsp_types::InitializedParams) {
        self.client.log_message(lsp::MessageType::INFO, "Spectre initialized").await;
        let backend = self.clone();
        tokio::spawn(async move {
            let host = backend.host.clone();
            let port = backend.port;
            let _ = run_tcp(&host, port, backend).await;
        });
        let backend = self.clone();
        tokio::spawn(async move {
            let host = backend.host.clone();
            let ws_port = backend.ws_port;
            let _ = run_ws(&host, ws_port, backend).await;
        });
    }

    async fn shutdown(&self) -> RpcResult<()> { Ok(()) }

    async fn execute_command(&self, params: lsp::ExecuteCommandParams) -> RpcResult<Option<serde_json::Value>> {
        let cmd = params.command.clone();
        match cmd.as_str() {
            "spectre.clearAll" => {
                let mut st = self.state.lock().await;
                for (uri, list) in st.diags.iter_mut() {
                    list.clear();
                    self.client.publish_diagnostics(uri.clone(), list.clone(), None).await;
                }
                Ok(None)
            }
            "spectre.clearFile" => {
                let a = params.arguments.into_iter().next();
                if let Some(a) = a {
                    let target = if let Some(s) = a.as_str() { s.to_string() } else { a.to_string() };
                    let uri = if target.starts_with("file://") {
                        Url::parse(&target).ok()
                    } else {
                        Url::from_file_path(PathBuf::from(target)).ok()
                    };
                    if let Some(u) = uri {
                        let mut st = self.state.lock().await;
                        if let Some(list) = st.diags.get_mut(&u) { list.clear(); }
                        self.client.publish_diagnostics(u, vec![], None).await;
                    }
                }
                Ok(None)
            }
            "spectre.enableNextjs" => {
                self.enable_nextjs().await;
                Ok(None)
            }
            "spectre.disableNextjs" => {
                self.disable_nextjs().await;
                Ok(None)
            }
            _ => Ok(None),
        }
    }
}

fn file_to_url(p: &str) -> Option<Url> {
    let pb = PathBuf::from(p);
    Url::from_file_path(pb).ok()
}

fn make_diag(line: u32, col: u32, level: &str, message: &str) -> Diagnostic {
    let l = line.saturating_sub(1);
    let c = col.saturating_sub(1);
    let range = Range { start: Position::new(l, 0), end: Position::new(l, c) };
    let sev = Some(match level.to_ascii_lowercase().as_str() {
        "error" => DiagnosticSeverity::ERROR,
        "warn" | "warning" => DiagnosticSeverity::WARNING,
        "hint" => DiagnosticSeverity::HINT,
        _ => DiagnosticSeverity::INFORMATION,
    });
    Diagnostic { range, severity: sev, code: None, code_description: None, source: Some("console".into()), message: format!("[{}] {}", level, message), related_information: None, tags: None, data: None }
}

async fn handle_event(backend: &Backend, ev: LogEvent) {
    let file = ev.file.unwrap_or_default();
    if file.is_empty() { return; }
    let uri = match file_to_url(&file) { Some(u) => u, None => return };
    let line = ev.line.unwrap_or(1);
    let col = ev.column.unwrap_or(1);
    let level = ev.level.unwrap_or_else(|| "log".into());
    let msg = ev.message.unwrap_or_default();

    let diag = make_diag(line, col, &level, &msg);

    let mut st = backend.state.lock().await;
    let list = st.diags.entry(uri.clone()).or_default();
    list.push(diag);
    if list.len() > backend.diag_cap {
        let excess = list.len() - backend.diag_cap;
        list.drain(0..excess);
    }
    backend.client.publish_diagnostics(uri, list.clone(), None).await;
}

async fn handle_conn(stream: TcpStream, backend: Backend) {
    let reader = BufReader::new(stream);
    let mut lines = reader.lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if line.trim().is_empty() { continue; }
        match serde_json::from_str::<LogEvent>(&line) {
            Ok(ev) => handle_event(&backend, ev).await,
            Err(_) => { /* ignore bad lines */ }
        }
    }
}

async fn run_tcp(host: &str, port: u16, backend: Backend) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let addr = format!("{}:{}", host, port);
    let listener = TcpListener::bind(&addr).await?;
    backend.client.log_message(lsp::MessageType::INFO, format!("Spectre TCP ingest on {}", addr)).await;
    loop {
        let (stream, _) = listener.accept().await?;
        let be = backend.clone();
        tokio::spawn(handle_conn(stream, be));
    }
}

#[derive(Debug, Clone, Deserialize)]
struct BrowserEvent {
    #[serde(default)]
    relpath: Option<String>,
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    line: Option<u32>,
    #[serde(default)]
    column: Option<u32>,
    #[serde(default)]
    level: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

async fn run_ws(host: &str, port: u16, backend: Backend) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let addr = format!("{}:{}", host, port);
    let listener = TcpListener::bind(&addr).await?;
    backend.client.log_message(lsp::MessageType::INFO, format!("Spectre WS ingest on ws://{}", addr)).await;
    loop {
        let (stream, _) = listener.accept().await?;
        let be = backend.clone();
        tokio::spawn(async move {
            if let Ok(ws) = ws_accept(stream).await {
                let (mut sink, mut src) = ws.split();
                while let Some(Ok(msg)) = src.next().await {
                    if msg.is_text() {
                        if let Ok(ev) = serde_json::from_str::<BrowserEvent>(&msg.into_text().unwrap_or_default()) {
                            let rel = ev.relpath.clone();
                            let mut file_path = ev.file.clone().unwrap_or_default();
                            if file_path.is_empty() {
                                if let Some(rel) = rel {
                                    if let Some(root) = be.workspace_root().await {
                                        let joined = root.join(rel.trim_start_matches("./"));
                                        file_path = joined.to_string_lossy().to_string();
                                    }
                                }
                            }
                            if !file_path.is_empty() {
                                handle_event(&be, LogEvent{
                                    file: Some(file_path),
                                    line: ev.line,
                                    column: ev.column,
                                    level: ev.level,
                                    message: ev.message,
                                }).await;
                            }
                        }
                    } else if msg.is_close() { break; }
                }
                let _ = sink.send(WsMessage::Close(None)).await;
            }
        });
    }
}

const HOOK_JS: &str = include_str!("../../hooks/node/spectre_hook.js");
const BROWSER_JS: &str = r#"/* Spectre browser hook (dev) */
(function(){
  if (typeof window === 'undefined') return;
  var WS_PORT = (window.__SPECTRE_WS_PORT||8124);
  var HOST = (window.__SPECTRE_HOST||'127.0.0.1');
  var ENABLED = true;
  function stringifyArgs(args){
    try { return Array.prototype.map.call(args, function(a){
      if (typeof a === 'string') return a;
      try { return JSON.stringify(a); } catch(_) { return String(a); }
    }).join(' ');} catch(_) { return '[unserializable args]'; }
  }
  function parseFrame(stack){
    var lines = (stack||'').split('\n');
    for (var i=0;i<lines.length;i++){
      var line = lines[i];
      var m = line.match(/(webpack-internal:\/\/\/\.\/[^:]+):(\d+):(\d+)/);
      if (m) return { relpath: m[1].replace('webpack-internal:///./',''), line: parseInt(m[2]||'1',10), column: parseInt(m[3]||'1',10) };
      var m2 = line.match(/\((https?:[^)]+):(\d+):(\d+)\)/) || line.match(/\s(https?:\S+):(\d+):(\d+)/);
      if (m2) {
        // Try to pull a relative module path after '/_next/' if present
        var url = m2[1];
        var rel = null;
        var idx = url.indexOf('/app/'); if (idx === -1) idx = url.indexOf('/src/');
        if (idx !== -1) rel = url.slice(idx+1);
        return { relpath: rel, line: parseInt(m2[2]||'1',10), column: parseInt(m2[3]||'1',10) };
      }
    }
    return null;
  }
  function Client(){ this.ws=null; this.q=[]; this.reconnect(); }
  Client.prototype.reconnect=function(){
    var self=this; try{
      self.ws = new WebSocket('ws://'+HOST+':'+WS_PORT);
      self.ws.onopen=function(){ while(self.q.length){ self.ws.send(self.q.shift()); } };
      self.ws.onclose=function(){ setTimeout(function(){ self.reconnect(); }, 400); };
      self.ws.onerror=function(){ try{ self.ws.close(); }catch(_){} };
    }catch(_){ setTimeout(function(){ self.reconnect(); }, 800); }
  };
  Client.prototype.send=function(obj){ try{ var s=JSON.stringify(obj); if(this.ws && this.ws.readyState===1){ this.ws.send(s); } else { this.q.push(s); } }catch(_){} };
  var client = ENABLED ? new Client() : null;
  function wrap(level, fn){
    return function(){
      try {
        if (client){
          var e = new Error();
          var f = parseFrame(String(e.stack||'')) || {};
          client.send({ level: level, relpath: f.relpath||'', line: f.line||1, column: f.column||1, message: stringifyArgs(arguments) });
        }
      } catch(_){}
      try { return fn.apply(console, arguments); } catch(_){ }
    };
  }
  if (ENABLED && typeof console !== 'undefined'){
    console.log = wrap('log', console.log.bind(console));
    console.info = wrap('info', console.info.bind(console));
    console.warn = wrap('warn', console.warn.bind(console));
    console.error = wrap('error', console.error.bind(console));
    console.debug = wrap('debug', console.debug.bind(console));
  }
})();
"#;

impl Backend {
    async fn workspace_root(&self) -> Option<PathBuf> {
        let st = self.state.lock().await;
        let uri = st.root_uri.clone()?;
        if uri.scheme() == "file" {
            return uri.to_file_path().ok();
        }
        None
    }

    async fn enable_nextjs(&self) {
        if let Some(root) = self.workspace_root().await {
            let dir = root.join(".spectre");
            let _ = fs::create_dir_all(&dir);
            let hook_path = dir.join("spectre_hook.js");
            let _ = fs::write(&hook_path, HOOK_JS);
            // Write browser hook for client logs
            let browser_path = dir.join("spectre_browser.js");
            let _ = fs::write(&browser_path, BROWSER_JS);

            let pkg_path = root.join("package.json");
            if let Ok(pkg_text) = fs::read_to_string(&pkg_path) {
                if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&pkg_text) {
                    let scripts = v.get_mut("scripts").and_then(|s| s.as_object_mut());
                    if let Some(scripts) = scripts {
                        let dev = scripts.get("dev").and_then(|s| s.as_str()).unwrap_or("next dev");
                        let hook_abs = hook_path.to_string_lossy();
                        let prefix = format!("SPECTRE=1 SPECTRE_HOST=127.0.0.1 SPECTRE_PORT=8123 SPECTRE_WS_PORT=8124 NEXT_PUBLIC_SPECTRE_BROWSER=1 NODE_OPTIONS=\"--enable-source-maps --require {} $NODE_OPTIONS\" ", hook_abs);
                        let new_dev = if dev.contains("spectre_hook.js") { dev.to_string() } else { format!("{}{}", prefix, dev) };
                        scripts.insert("dev".into(), serde_json::Value::String(new_dev));
                        if let Ok(new_text) = serde_json::to_string_pretty(&v) {
                            let _ = fs::write(&pkg_path, new_text);
                        }
                    }
                }
            }
            // Ensure browser hook import in _app
            let pages = root.join("pages");
            let import_line = "import '../.spectre/spectre_browser.js';\n";
            let app_js = pages.join("_app.js");
            let app_tsx = pages.join("_app.tsx");
            if app_js.exists() || app_tsx.exists() {
                let path = if app_js.exists() { app_js } else { app_tsx };
                if let Ok(mut content) = fs::read_to_string(&path) {
                    if !content.contains(".spectre/spectre_browser.js") {
                        content = format!("{}{}", import_line, content);
                        let _ = fs::write(&path, content);
                    }
                }
            } else {
                let _ = fs::create_dir_all(&pages);
                let minimal = "import '../.spectre/spectre_browser.js';\nexport default function App({ Component, pageProps }) { return <Component {...pageProps} /> }\n";
                let _ = fs::write(&app_js, minimal);
            }
        }
    }

    async fn disable_nextjs(&self) {
        if let Some(root) = self.workspace_root().await {
            let pkg_path = root.join("package.json");
            if let Ok(pkg_text) = fs::read_to_string(&pkg_path) {
                if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&pkg_text) {
                    if let Some(scripts) = v.get_mut("scripts").and_then(|s| s.as_object_mut()) {
                        if let Some(dev) = scripts.get_mut("dev") {
                            if let Some(s) = dev.as_str() {
                                let cleaned = s
                                    .replace("SPECTRE=1", "")
                                    .replace("SPECTRE_HOST=127.0.0.1", "")
                                    .replace("SPECTRE_PORT=8123", "")
                                    .replace("SPECTRE_WS_PORT=8124", "")
                                    .replace("NEXT_PUBLIC_SPECTRE_BROWSER=1", "");
                                let cleaned = cleaned
                                    .replace("NODE_OPTIONS=\"--enable-source-maps --require", "")
                                    .replace("NODE_OPTIONS=\"--require", "")
                                    .replace("$NODE_OPTIONS\"", "");
                                let cleaned = cleaned.replace("  ", " ").trim().to_string();
                                *dev = serde_json::Value::String(cleaned);
                            }
                        }
                        if let Ok(new_text) = serde_json::to_string_pretty(&v) {
                            let _ = fs::write(&pkg_path, new_text);
                        }
                    }
                }
            }
            // Remove import line if exists
            for path in [root.join("pages/_app.js"), root.join("pages/_app.tsx")] {
                if let Ok(content) = fs::read_to_string(&path) {
                    if content.contains(".spectre/spectre_browser.js") {
                        let newc = content.replace("import '../.spectre/spectre_browser.js';\n", "");
                        let _ = fs::write(&path, newc);
                    }
                }
            }
        }
    }
}

#[tokio::main(flavor = "multi_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let host = std::env::var("SPECTRE_HOST").ok()
        .unwrap_or_else(|| "127.0.0.1".into());
    let port: u16 = std::env::var("SPECTRE_PORT").ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8123);
    let cap: usize = std::env::var("SPECTRE_DIAG_CAP").ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(50);
    let ws_port: u16 = std::env::var("SPECTRE_WS_PORT").ok().and_then(|s| s.parse().ok()).unwrap_or(8124);

    let (service, socket) = LspService::new(|client| Backend::new(client, cap, host.clone(), port, ws_port));
    Server::new(tokio::io::stdin(), tokio::io::stdout(), socket).serve(service).await;
    Ok(())
}
