use std::{
    collections::{BTreeMap, HashSet},
    fmt,
    time::Duration,
};

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use ureq::{Agent, RequestBuilder, http::Response};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Rule,
    Global,
    Direct,
}

impl Mode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Rule => "rule",
            Self::Global => "global",
            Self::Direct => "direct",
        }
    }
}

impl<'de> Deserialize<'de> for Mode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mode = String::deserialize(deserializer)?;
        match mode.to_ascii_lowercase().as_str() {
            "rule" => Ok(Self::Rule),
            "global" => Ok(Self::Global),
            "direct" => Ok(Self::Direct),
            _ => Err(serde::de::Error::unknown_variant(
                &mode,
                &["rule", "global", "direct"],
            )),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub struct State {
    pub mode: Mode,
    #[serde(default)]
    pub tun: Tun,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Tun {
    #[serde(default)]
    pub enable: bool,
}

#[derive(Deserialize)]
struct Proxies {
    proxies: BTreeMap<String, Proxy>,
}

#[derive(Deserialize)]
struct Proxy {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    hidden: bool,
    #[serde(default)]
    now: String,
    #[serde(default)]
    all: Vec<String>,
}

pub struct Selector {
    pub name: String,
    pub choices: Vec<String>,
    pub selected: String,
    pub node: Option<String>,
}

impl Proxies {
    fn resolve<'a>(&'a self, mut name: &'a str) -> Option<String> {
        let mut visited = HashSet::new();
        while let Some(proxy) = self.proxies.get(name) {
            if proxy.all.is_empty() {
                break;
            }
            if !visited.insert(name) {
                return None;
            }
            name = &proxy.now;
        }
        // Provider nodes may only appear in the group's choice list.
        (!name.is_empty()).then(|| name.to_owned())
    }

    fn selectors(&self, mode: Mode) -> Vec<Selector> {
        self.proxies
            .iter()
            .filter(|(name, proxy)| {
                proxy.kind == "Selector"
                    && !proxy.hidden
                    && !proxy.all.is_empty()
                    && !matches!(name.as_str(), "" | "." | "..")
                    && match mode {
                        Mode::Rule => *name != "GLOBAL",
                        Mode::Global => *name == "GLOBAL",
                        Mode::Direct => false,
                    }
            })
            .map(|(name, proxy)| Selector {
                name: name.clone(),
                choices: proxy.all.clone(),
                selected: proxy.now.clone(),
                node: self.resolve(&proxy.now),
            })
            .collect()
    }
}

#[derive(Debug)]
pub enum Error {
    Request(ureq::Error),
    Unauthorized,
    Status(u16),
    Response(ureq::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Request(err) => write!(f, "控制器请求失败：{err}"),
            Self::Unauthorized => f.write_str("控制器鉴权失败 (401)，请检查密钥"),
            Self::Status(code) => write!(f, "控制器返回 HTTP {code}"),
            Self::Response(err) => write!(f, "控制器响应无效：{err}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Request(err) | Self::Response(err) => Some(err),
            _ => None,
        }
    }
}

pub struct Client {
    agent: Agent,
    controller: String,
    authorization: Option<String>,
}

impl Client {
    pub fn new(controller: &str, secret: &str) -> Self {
        let agent = Agent::new_with_config(
            Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(3)))
                .http_status_as_error(false)
                .max_redirects(0)
                .proxy(None)
                .build(),
        );
        Self {
            agent,
            controller: controller.to_owned(),
            authorization: (!secret.is_empty()).then(|| format!("Bearer {secret}")),
        }
    }

    pub fn get(&self) -> Result<State, Error> {
        let request = self.authorize(self.agent.get(format!("{}/configs", self.controller)));
        check(request.call())?
            .body_mut()
            .read_json()
            .map_err(Error::Response)
    }

    pub fn selectors(&self, mode: Mode) -> Result<Vec<Selector>, Error> {
        if mode == Mode::Direct {
            return Ok(Vec::new());
        }
        let request = self.authorize(self.agent.get(format!("{}/proxies", self.controller)));
        let proxies: Proxies = check(request.call())?
            .body_mut()
            .read_json()
            .map_err(Error::Response)?;
        Ok(proxies.selectors(mode))
    }

    pub fn select_proxy(&self, group: &str, name: &str) -> Result<(), Error> {
        const SEGMENT: &percent_encoding::AsciiSet = &NON_ALPHANUMERIC
            .remove(b'-')
            .remove(b'_')
            .remove(b'.')
            .remove(b'~');
        let segment = utf8_percent_encode(group, SEGMENT);
        let request = self.authorize(
            self.agent
                .put(format!("{}/proxies/{segment}", self.controller)),
        );
        check(request.send_json(json!({ "name": name }))).map(|_| ())
    }

    pub fn set_mode(&self, mode: Mode) -> Result<(), Error> {
        self.patch(json!({ "mode": mode.as_str() }))
    }

    pub fn set_tun(&self, enabled: bool) -> Result<(), Error> {
        self.patch(json!({ "tun": { "enable": enabled } }))
    }

    pub fn reload(&self) -> Result<(), Error> {
        let url = format!("{}/configs?force=true", self.controller);
        let request = self.authorize(self.agent.put(&url));
        check(request.send_json(json!({ "path": "", "payload": "" }))).map(|_| ())
    }

    fn patch(&self, payload: Value) -> Result<(), Error> {
        let request = self.authorize(self.agent.patch(format!("{}/configs", self.controller)));
        check(request.send_json(payload)).map(|_| ())
    }

    fn authorize<B>(&self, request: RequestBuilder<B>) -> RequestBuilder<B> {
        match &self.authorization {
            Some(value) => request.header("Authorization", value.as_str()),
            None => request,
        }
    }
}

fn check(result: Result<Response<ureq::Body>, ureq::Error>) -> Result<Response<ureq::Body>, Error> {
    let response = result.map_err(Error::Request)?;
    match response.status().as_u16() {
        200..=299 => Ok(response),
        401 => Err(Error::Unauthorized),
        code => Err(Error::Status(code)),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        thread,
        time::Instant,
    };

    use super::*;

    const SECRET: &str = "test-secret";

    fn exchange<T>(
        response: Option<(&str, &str)>,
        secret: &str,
        request: impl FnOnce(&Client) -> T,
    ) -> (T, Vec<String>, Vec<u8>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let client = Client::new(
            &format!("http://{}", listener.local_addr().unwrap()),
            secret,
        );
        let response = response.map(|(status, body)| {
            format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
        });
        let server = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(4);
            let stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < deadline, "client did not connect");
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(err) => panic!("mock accept failed: {err}"),
                }
            };
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut stream = BufReader::new(stream);
            let mut headers = Vec::new();
            loop {
                let mut line = String::new();
                assert_ne!(stream.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                headers.push(line.trim_end().to_owned());
            }

            let len = headers
                .iter()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse().unwrap())
                })
                .unwrap_or(0);
            let mut body = vec![0; len];
            stream.read_exact(&mut body).unwrap();
            if let Some(response) = response {
                stream.get_mut().write_all(response.as_bytes()).unwrap();
            }
            (headers, body)
        });
        let result = request(&client);
        let (headers, body) = server.join().unwrap();
        (result, headers, body)
    }

    fn assert_authorized(headers: &[String]) {
        assert!(
            headers
                .iter()
                .any(|line| line.split_once(':').is_some_and(|(name, value)| {
                    name.eq_ignore_ascii_case("authorization")
                        && value.trim() == "Bearer test-secret"
                }))
        );
    }

    #[test]
    fn get_parses_case_insensitive_modes_and_default_tun() {
        for (body, mode, enabled) in [
            (r#"{"mode":"RuLe","tun":{"enable":true}}"#, Mode::Rule, true),
            (r#"{"mode":"GLOBAL"}"#, Mode::Global, false),
            (r#"{"mode":"dIrEcT","tun":{}}"#, Mode::Direct, false),
        ] {
            let (result, headers, request_body) =
                exchange(Some(("200 OK", body)), SECRET, Client::get);
            assert_eq!(headers[0], "GET /configs HTTP/1.1");
            assert_authorized(&headers);
            assert!(request_body.is_empty());
            assert_eq!(
                result.unwrap(),
                State {
                    mode,
                    tun: Tun { enable: enabled }
                }
            );
        }
    }

    #[test]
    fn selectors_follow_nested_groups_and_handle_cycles() {
        let body = r#"{"proxies":{
            "GLOBAL":{"type":"Selector","now":"A","all":["A"]},
            "A":{"type":"Selector","now":"auto","all":["auto","DIRECT"]},
            "auto":{"type":"URLTest","now":"HK","all":["HK","JP"]},
            "private":{"type":"Selector","hidden":true,"all":["HK"]},
            "loop":{"type":"Selector","now":"loop","all":["loop"]},
            "DIRECT":{"type":"Direct"}
        }}"#;
        let (result, headers, _) =
            exchange(Some(("200 OK", body)), SECRET, |c| c.selectors(Mode::Rule));
        assert_eq!(headers[0], "GET /proxies HTTP/1.1");
        assert_authorized(&headers);
        let groups = result.unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].selected, "auto");
        assert_eq!(groups[0].node.as_deref(), Some("HK"));
        assert!(groups[1].node.is_none());
        let proxies: Proxies = serde_json::from_str(body).unwrap();
        assert!(proxies.selectors(Mode::Direct).is_empty());
        let global = proxies.selectors(Mode::Global);
        assert_eq!(global.len(), 1);
        assert_eq!(global[0].name, "GLOBAL");
        assert_eq!(global[0].node.as_deref(), Some("HK"));
    }

    #[test]
    fn selection_encodes_one_path_segment_and_preserves_node_names() {
        let (result, headers, body) = exchange(Some(("204 No Content", "")), SECRET, |c| {
            c.select_proxy("组 A/B?#%", "香港_1 \"A\"")
        });
        result.unwrap();
        assert_eq!(
            headers[0],
            "PUT /proxies/%E7%BB%84%20A%2FB%3F%23%25 HTTP/1.1"
        );
        assert_authorized(&headers);
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            json!({"name":"香港_1 \"A\""})
        );
        let (result, _, _) = exchange(Some(("400 Bad Request", "")), SECRET, |c| {
            c.select_proxy("A", "gone")
        });
        assert!(matches!(result, Err(Error::Status(400))));
    }

    #[test]
    fn patch_sends_mode_and_tun_payloads() {
        let requests = [
            (json!({"mode":"rule"}), Some(Mode::Rule), false),
            (json!({"mode":"global"}), Some(Mode::Global), false),
            (json!({"mode":"direct"}), Some(Mode::Direct), false),
            (json!({"tun":{"enable":true}}), None, true),
            (json!({"tun":{"enable":false}}), None, false),
        ];
        for (expected, mode, tun) in requests {
            let (result, headers, body) =
                exchange(Some(("204 No Content", "")), SECRET, |client| match mode {
                    Some(mode) => client.set_mode(mode),
                    None => client.set_tun(tun),
                });
            result.unwrap();
            assert_eq!(headers[0], "PATCH /configs HTTP/1.1");
            assert_authorized(&headers);
            assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), expected);
        }
    }

    #[test]
    fn put_reloads_configuration_with_force() {
        let (result, headers, body) =
            exchange(Some(("204 No Content", "")), SECRET, Client::reload);
        result.unwrap();
        assert_eq!(headers[0], "PUT /configs?force=true HTTP/1.1");
        assert_authorized(&headers);
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            json!({ "path": "", "payload": "" })
        );
    }

    #[test]
    fn classifies_http_transport_and_decode_errors() {
        let (result, headers, _) = exchange(Some(("401 Unauthorized", "")), "", Client::get);
        assert!(matches!(result, Err(Error::Unauthorized)));
        assert!(
            !headers
                .iter()
                .any(|line| line.to_ascii_lowercase().starts_with("authorization:"))
        );
        let (result, _, _) = exchange(Some(("503 Service Unavailable", "")), SECRET, |client| {
            client.set_tun(true)
        });
        assert!(matches!(result, Err(Error::Status(503))));
        let (result, _, _) = exchange(Some(("302 Found", "")), "", Client::get);
        assert!(matches!(result, Err(Error::Status(302))));
        let (result, _, _) = exchange(Some(("200 OK", r#"{"mode":"unknown"}"#)), "", Client::get);
        assert!(matches!(result, Err(Error::Response(_))));
        let (result, _, _) = exchange(None, "", Client::get);
        assert!(matches!(result, Err(Error::Request(_))));
    }
}
