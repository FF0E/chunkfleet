//! Walks through the panel's API and the agents' link as an owner and an agent would, against a real
//! PostgreSQL and with the core as a process of its own.
//!
//! It runs when TEST_DATABASE names a database that it may empty, such as
//! `postgres://test:test@127.0.0.1/test`, and does nothing otherwise, so a plain `cargo test` needs no database.
//! The core is kept from the internet, so no server program is ever fetched: a module that is switched on
//! stays "waiting", which is as far as a test without real servers goes.

use messages::agent::{Exit, ExitKind, Facts, InstanceReport, PROTOCOL, State, Sync, Usage};
use serde_json::{Value, json};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use uuid::Uuid;

struct Core {
    child: Child,
    dir: PathBuf,
    base: String,
    password: String,
    http: reqwest::Client,
}

impl Drop for Core {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn core() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_core"));
    // Nothing answers on port 9, so every download fails at once.
    c.env("HTTPS_PROXY", "http://127.0.0.1:9").env("RUST_LOG", "warn");
    c
}

impl Core {
    /// Empties the database, sets the core up in a folder of its own and starts it.
    async fn start(database: &str) -> Core {
        let pool = sqlx::PgPool::connect(database)
            .await
            .expect("TEST_DATABASE must be reachable");
        sqlx::raw_sql("DROP SCHEMA public CASCADE; CREATE SCHEMA public")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
        let dir = std::env::temp_dir().join(format!("core-api-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let config = dir.join("core.toml");
        let text = format!(
            "listen = \"127.0.0.1:{port}\"\ndata = \"{}\"\ndatabase = \"{database}\"\n",
            dir.display()
        );
        std::fs::write(&config, text).unwrap();
        let init = core()
            .args(["init", "--config"])
            .arg(&config)
            .args([
                "--value",
                "PG_HOST=127.0.0.1",
                "--secret",
                "LUCKPERMS_DB_PASSWORD=from-the-script",
            ])
            .output()
            .unwrap();
        assert!(
            init.status.success(),
            "core init: {}",
            String::from_utf8_lossy(&init.stderr)
        );
        let said = String::from_utf8_lossy(&init.stdout).into_owned();
        let password = said
            .split_whitespace()
            .find(|w| w.parse::<Uuid>().is_ok())
            .expect("init shows the password")
            .to_string();
        let mut core = Core {
            child: Self::serve(&config),
            dir,
            base: format!("http://127.0.0.1:{port}"),
            password,
            http: reqwest::Client::builder().no_proxy().build().unwrap(),
        };
        core.wait().await;
        core
    }

    fn serve(config: &std::path::Path) -> Child {
        core()
            .args(["serve", "--config"])
            .arg(config)
            .stdout(Stdio::null())
            .spawn()
            .unwrap()
    }

    async fn wait(&mut self) {
        for _ in 0..100 {
            if self.http.get(format!("{}/api/session", self.base)).send().await.is_ok() {
                return;
            }
            assert!(
                self.child.try_wait().unwrap().is_none(),
                "the core ended while starting"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("the core does not answer");
    }

    /// Stops the core and starts it again on the same database and folder.
    async fn restart(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.child = Self::serve(&self.dir.join("core.toml"));
        self.wait().await;
    }

    /// One request with the admin password, and its status and JSON.
    async fn call(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let mut r = self
            .http
            .request(method.parse().unwrap(), format!("{}{path}", self.base))
            .bearer_auth(&self.password);
        if !body.is_null() {
            r = r.json(&body);
        }
        let resp = r.send().await.unwrap();
        (resp.status().as_u16(), resp.json().await.unwrap_or(Value::Null))
    }

    /// A request that must work.
    async fn ok(&self, method: &str, path: &str, body: Value) -> Value {
        let (status, answer) = self.call(method, path, body).await;
        assert_eq!(status, 200, "{method} {path}: {answer}");
        answer
    }

    /// One module as the Modules page gets it.
    async fn module(&self, name: &str) -> Value {
        let all = self.ok("GET", "/api/modules", Value::Null).await;
        all.as_array()
            .unwrap()
            .iter()
            .find(|m| m["name"] == name)
            .unwrap()
            .clone()
    }

    /// A request the core must refuse, and its reason.
    async fn refused(&self, method: &str, path: &str, body: Value) -> String {
        let (status, answer) = self.call(method, path, body).await;
        assert!(
            (400..500).contains(&status),
            "{method} {path} was not refused: {status} {answer}"
        );
        answer["error"].as_str().unwrap_or_default().to_string()
    }

    async fn upload(&self, zip: Vec<u8>) -> (u16, Value) {
        let mut body = b"--x\r\nContent-Disposition: form-data; name=\"file\"; filename=\"m.zip\"\r\n\r\n".to_vec();
        body.extend(zip);
        body.extend(b"\r\n--x--\r\n");
        let resp = self
            .http
            .post(format!("{}/api/modules/upload", self.base))
            .bearer_auth(&self.password)
            .header("content-type", "multipart/form-data; boundary=x")
            .body(body)
            .send()
            .await
            .unwrap();
        (resp.status().as_u16(), resp.json().await.unwrap_or(Value::Null))
    }

    /// An agent's call with its node token, and the status and answer.
    async fn sync(&self, token: &str, instances: Vec<InstanceReport>) -> (u16, Value) {
        self.sync_from(token, &self.base, instances).await
    }

    /// The same from an agent that reaches the core at `core`.
    async fn sync_from(&self, token: &str, core: &str, instances: Vec<InstanceReport>) -> (u16, Value) {
        let report = Sync {
            protocol: PROTOCOL,
            version: "test".into(),
            list: 0,
            core: core.to_string(),
            facts: facts(),
            usage: Usage {
                cpu: 1.0,
                memory_used_mb: 1000,
                disk_free_mb: 50_000,
                disk_total_mb: 100_000,
            },
            instances,
            answers: vec![],
        };
        let resp = self
            .http
            .post(format!("{}/api/agent/sync", self.base))
            .bearer_auth(token)
            .json(&report)
            .send()
            .await
            .unwrap();
        (resp.status().as_u16(), resp.json().await.unwrap_or(Value::Null))
    }
}

fn facts() -> Facts {
    Facts {
        hostname: "test-machine".into(),
        arch: "x86_64".into(),
        cpus: 4,
        memory_mb: 8192,
        addresses: vec!["10.0.0.2".into()],
    }
}

fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, text) in files {
        w.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(text.as_bytes()).unwrap();
    }
    w.finish().unwrap().into_inner()
}

const LAYER: &str = r#"
name   = "common"
layer  = true
render = ["plugins/db.yml"]
[settings.DB_PASSWORD]
label  = "Database password"
secret = true
"#;

const SMP: &str = r#"
name       = "smp"
label      = "Survival"
platform   = "pumpkin"
version    = "0.2.2"
build      = "26.3-26.60"
memory     = "2G"
slots      = 20
persistent = true
base       = ["common"]
render     = ["motd.txt"]
[settings.MOTD]
label   = "Greeting"
default = "Hello"
"#;

fn names(list: &Value) -> Vec<&str> {
    list.as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x["name"].as_str())
        .collect()
}

#[tokio::test]
async fn the_api_from_the_first_sign_in_to_the_last_removal() {
    let Ok(database) = std::env::var("TEST_DATABASE") else {
        eprintln!("TEST_DATABASE is not set: the API test did not run");
        return;
    };
    let mut core = Core::start(&database).await;

    // Signing in: only the admin password opens the API.
    let anonymous = core.http.get(format!("{}/api/nodes", core.base)).send().await.unwrap();
    assert_eq!(anonymous.status(), 401);
    let wrong = json!({"password": Uuid::new_v4().to_string()});
    let refused = core
        .http
        .post(format!("{}/api/session", core.base))
        .json(&wrong)
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), 401);
    let right = json!({"password": core.password});
    let signed_in = core
        .http
        .post(format!("{}/api/session", core.base))
        .json(&right)
        .send()
        .await
        .unwrap();
    assert_eq!(signed_in.status(), 204);
    assert!(signed_in.headers()["set-cookie"].to_str().unwrap().contains("HttpOnly"));
    assert_eq!(core.ok("GET", "/api/session", Value::Null).await["signed_in"], true);

    // Settings: addresses, and values for every module.
    core.ok(
        "PATCH",
        "/api/settings",
        json!({"machines_url": "https://machines.example.net/"}),
    )
    .await;
    let secret =
        json!({"values": [{"name": "API_KEY", "value": "s3cret", "secret": true}, {"name": "REGION", "value": "eu"}]});
    core.ok("PATCH", "/api/settings", secret).await;
    assert!(
        core.refused(
            "PATCH",
            "/api/settings",
            json!({"machines_url": "machines.example.net"})
        )
        .await
        .contains("https://")
    );
    let settings = core.ok("GET", "/api/settings", Value::Null).await;
    assert_eq!(settings["machines_url"], "https://machines.example.net");
    // What the install script named at the first set up is among the values, a secret as a secret.
    let from_script = |name: &str| {
        settings["values"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["name"] == name)
            .cloned()
    };
    assert_eq!(from_script("PG_HOST").unwrap()["value"], "127.0.0.1");
    assert_eq!(from_script("LUCKPERMS_DB_PASSWORD").unwrap()["value"], Value::Null);
    let key = settings["values"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == "API_KEY")
        .unwrap();
    assert_eq!(
        (&key["value"], &key["has_value"]),
        (&Value::Null, &json!(true)),
        "a secret is never shown"
    );
    core.ok("PATCH", "/api/settings", json!({"remove_values": ["REGION"]}))
        .await;

    // A node: added in the panel, enrolled by its agent with the command's one time token.
    assert!(
        core.refused("POST", "/api/nodes", json!({"name": "Node One"}))
            .await
            .contains("lowercase")
    );
    let added = core.ok("POST", "/api/nodes", json!({"name": "node-1"})).await;
    let node = added["id"].as_str().unwrap().to_string();
    let command = added["command"].as_str().unwrap();
    assert!(command.starts_with("curl -fsSL https://machines.example.net/install-agent.sh | sudo bash -s -- --token "));
    let install_token = command.rsplit(' ').next().unwrap();
    let enroll = json!({"token": install_token, "protocol": PROTOCOL, "facts": facts()});
    let enrolled = core
        .http
        .post(format!("{}/api/agent/enroll", core.base))
        .json(&enroll)
        .send()
        .await
        .unwrap();
    assert_eq!(enrolled.status(), 200);
    let token = enrolled.json::<Value>().await.unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();
    let again = core
        .http
        .post(format!("{}/api/agent/enroll", core.base))
        .json(&enroll)
        .send()
        .await
        .unwrap();
    assert_eq!(again.status(), 401, "the install token works once");
    let (status, answer) = core.sync(&token, vec![]).await;
    assert_eq!(status, 200, "{answer}");
    let nodes = core.ok("GET", "/api/nodes", Value::Null).await;
    let n = &nodes[0];
    assert_eq!(
        (&n["enrolled"], &n["online"], &n["memory_mb"]),
        (&json!(true), &json!(true), &json!(7168))
    );
    assert_eq!(
        n["core_url"], core.base,
        "a node that enrolled over loopback keeps to it"
    );
    assert!(
        n["update_command"]
            .as_str()
            .unwrap()
            .contains("/install-agent.sh | sudo bash"),
        "another build than the core's"
    );
    core.ok(
        "PATCH",
        &format!("/api/nodes/{node}"),
        json!({"game_address": "10.0.0.2", "port_min": 30100}),
    )
    .await;
    assert!(
        core.refused("PATCH", &format!("/api/nodes/{node}"), json!({"port_max": 99}))
            .await
            .contains("port range")
    );
    let install = core
        .ok("POST", &format!("/api/nodes/{node}/install"), Value::Null)
        .await;
    assert!(
        install["command"].as_str().unwrap().contains(&core.base),
        "from the address the node uses"
    );

    // Modules: a zip is checked whole before it is taken in.
    let (status, answer) = core.upload(zip(&[("readme.txt", "no description")])).await;
    assert_eq!(status, 400);
    assert!(answer["error"].as_str().unwrap().contains("module.toml"), "{answer}");
    let smp = zip(&[
        ("module.toml", SMP),
        ("motd.txt", "${MOTD} from ${MODULE}, ${DB_PASSWORD}"),
    ]);
    let (status, answer) = core.upload(smp.clone()).await;
    assert_eq!(status, 400);
    assert!(
        answer["error"].as_str().unwrap().contains("upload the layer first"),
        "{answer}"
    );
    let (status, answer) = core
        .upload(zip(&[
            ("module.toml", LAYER),
            ("plugins/db.yml", "address: ${PG_HOST}\npassword: ${DB_PASSWORD}"),
        ]))
        .await;
    assert_eq!((status, &answer["created"]), (200, &json!(true)), "{answer}");
    let unknown = zip(&[("module.toml", SMP), ("motd.txt", "${NOBODY_SET_THIS}")]);
    let (status, answer) = core.upload(unknown).await;
    assert_eq!(status, 400);
    assert!(
        answer["error"].as_str().unwrap().contains("${NOBODY_SET_THIS}"),
        "{answer}"
    );
    let (status, answer) = core.upload(smp.clone()).await;
    assert_eq!((status, &answer["added"]), (200, &json!(true)), "{answer}");
    let first = answer["sha256"].as_str().unwrap().to_string();
    let (_, answer) = core.upload(smp).await;
    assert_eq!(answer["added"], false, "the same zip is no new version");

    let modules = core.ok("GET", "/api/modules", Value::Null).await;
    assert_eq!(names(&modules), ["common", "smp"]);
    let m = modules.as_array().unwrap().iter().find(|m| m["name"] == "smp").unwrap();
    assert_eq!(
        (&m["label"], &m["memory_mb"], &m["node"]),
        (&json!("Survival"), &json!(2048), &json!(node))
    );
    // What the description names, or the exact build once the resolver has pinned it.
    assert!(
        m["versions"][0]["runs"].as_str().unwrap().starts_with("pumpkin 0.2.2"),
        "{m}"
    );
    let layer = modules
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "common")
        .unwrap();
    assert_eq!(
        (&layer["missing"], &layer["node"]),
        (&json!(["DB_PASSWORD"]), &Value::Null)
    );

    // Settings of a module: checked against its own description.
    core.ok(
        "PATCH",
        "/api/modules/common",
        json!({"values": {"DB_PASSWORD": "hunter2"}}),
    )
    .await;
    core.ok(
        "PATCH",
        "/api/modules/smp",
        json!({"values": {"memory": "3G", "slots": "30", "MOTD": "Welcome"}}),
    )
    .await;
    assert!(
        core.refused("PATCH", "/api/modules/smp", json!({"values": {"slots": "many"}}))
            .await
            .contains("whole number")
    );
    assert!(
        core.refused("PATCH", "/api/modules/smp", json!({"values": {"NOPE": "1"}}))
            .await
            .contains("no setting")
    );
    assert!(
        core.refused("PATCH", "/api/modules/nowhere", json!({"values": {}}))
            .await
            .contains("no module")
    );

    // A module that is made to be a lobby becomes the lobby while the network has none. The owner can choose
    // another module that runs a server.
    let hub = "name = \"hub\"\nplatform = \"pumpkin\"\nversion = \"0.2.2\"\nbuild = \"26.3-26.60\"\n\
               memory = \"1G\"\nslots = 100\npersistent = true\nlobby = true\n";
    assert_eq!(core.upload(zip(&[("module.toml", hub)])).await.0, 200);
    assert_eq!(core.ok("GET", "/api/settings", Value::Null).await["lobby"], "hub");
    assert!(
        core.refused("PATCH", "/api/settings", json!({"lobby": "common"}))
            .await
            .contains("not a module that runs")
    );
    core.ok("PATCH", "/api/settings", json!({"lobby": "smp"})).await;
    core.ok("DELETE", "/api/modules/hub", Value::Null).await;

    // Switching on: the server gets its UUID, and its node hears of it with the next call.
    assert!(
        core.refused("POST", "/api/modules/common/switch", json!({"on": true}))
            .await
            .contains("shared layer")
    );
    core.ok("POST", "/api/modules/smp/switch", json!({"on": true})).await;
    let modules = core.ok("GET", "/api/modules", Value::Null).await;
    let m = modules.as_array().unwrap().iter().find(|m| m["name"] == "smp").unwrap();
    let instance: Uuid = m["instance"].as_str().unwrap().parse().unwrap();
    assert_eq!(
        (&m["switched_on"], &m["slots"], &m["lobby"]),
        (&json!(true), &json!(30), &json!(true))
    );
    let (_, answer) = core.sync(&token, vec![]).await;
    let list = &answer["list"];
    assert_eq!(
        list["hold"],
        json!([instance]),
        "its program cannot be fetched here, so it waits: {answer}"
    );
    assert_eq!(list["node"]["game_address"], "10.0.0.2");
    assert_eq!(list["node"]["core"], core.base);
    let notices = core.ok("GET", "/api/notices", Value::Null).await;
    let waiting = notices
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["text"].as_str().unwrap().contains("not running yet"));
    assert_eq!(
        waiting.expect("a notice says what it waits for")["link"],
        "/modules/smp"
    );

    // The agent reports the server: the panel shows it, and what can be done follows how it does.
    let report = |state: State, last_exit: Option<Exit>| InstanceReport {
        id: instance,
        state,
        port: Some(30100),
        restart: 0,
        ready: state == State::Running,
        stale: false,
        slots: Some(30),
        since: Some(1_800_000_000),
        last_exit,
        error: None,
        cpu: Some(2.5),
        memory_mb: Some(900),
        ticks: (state == State::Running).then_some(6.0),
    };
    let crash = Exit {
        at: 1_800_000_100,
        kind: ExitKind::Crash,
        detail: "signal: killed".into(),
    };
    core.sync(&token, vec![report(State::Running, Some(crash.clone()))])
        .await;
    let instances = core.ok("GET", "/api/instances", Value::Null).await;
    let r = &instances["running"][0];
    assert_eq!(
        (&r["label"], &r["memory_limit_mb"], &r["state"]),
        (&json!("Survival"), &json!(3072), &json!("running"))
    );
    // A world that makes 6 ticks a second is slow, and a notice says so.
    assert_eq!((&r["ticks"], &r["pace"]), (&json!(6.0), &json!("slow")));
    let notices = core.ok("GET", "/api/notices", Value::Null).await;
    let slow = notices
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["text"].as_str().unwrap().contains("is slow"));
    assert_eq!(
        slow.expect("a notice about the slow world")["link"],
        format!("/instances/{instance}")
    );
    // The first set up gave the database's address as 127.0.0.1, which is right on the core's own machine.
    // A node that calls from another machine is told that its servers look in the wrong place.
    let about_address = |notices: &Value| -> bool {
        let mut texts = notices.as_array().unwrap().iter().filter_map(|n| n["text"].as_str());
        texts.any(|t| t.contains("smp on node") && t.contains("PG_HOST"))
    };
    assert!(!about_address(&notices), "{notices}");
    core.sync_from(
        &token,
        "https://machines.example.net",
        vec![report(State::Running, None)],
    )
    .await;
    assert!(about_address(&core.ok("GET", "/api/notices", Value::Null).await));
    let one = core.ok("GET", &format!("/api/instances/{instance}"), Value::Null).await;
    assert!(
        one["folder"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/persistent/{instance}"))
    );
    let offered = |one: &Value| -> Vec<String> {
        one["controls"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_string())
            .collect()
    };
    assert!(offered(&one).contains(&"restart".to_string()) && offered(&one).contains(&"kick".to_string()));
    assert!(!offered(&one).contains(&"start".to_string()));

    // A run's end is kept once, also when the core restarts and hears of it again.
    core.restart().await;
    core.sync(&token, vec![report(State::Running, Some(crash))]).await;
    let instances = core.ok("GET", "/api/instances", Value::Null).await;
    let past = instances["history"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["id"] == json!(instance))
        .unwrap();
    assert_eq!(past["events"].as_array().unwrap().len(), 1, "{past}");

    // Controls: off and on again from the server's own page.
    let control = |name: &str| format!("/api/instances/{instance}/controls/{name}");
    core.ok("POST", &control("stop"), json!({})).await;
    let one = core.ok("GET", &format!("/api/instances/{instance}"), Value::Null).await;
    assert_eq!(
        (offered(&one), &one["switched_on"]),
        (vec!["start".to_string()], &json!(false))
    );
    assert!(
        core.refused("POST", &control("restart"), json!({}))
            .await
            .contains("right now")
    );
    core.ok("POST", &control("start"), json!({})).await;
    core.ok("POST", "/api/modules/smp/restart", Value::Null).await;
    assert!(
        core.refused("POST", "/api/modules/nowhere/restart", Value::Null)
            .await
            .contains("no module")
    );
    core.sync(&token, vec![]).await;
    let one = core.ok("GET", &format!("/api/instances/{instance}"), Value::Null).await;
    assert_eq!(
        offered(&one),
        ["restart", "stop"],
        "switched on, and not reported as running"
    );
    assert_eq!((&one["running"], &one["node_name"]), (&Value::Null, &json!("node-1")));

    // Versions: a new one is added, made active, and the old one can go; the active one cannot.
    let newer = zip(&[("module.toml", SMP), ("motd.txt", "${MOTD}!")]);
    let (_, answer) = core.upload(newer).await;
    let second = answer["sha256"].as_str().unwrap().to_string();
    assert_eq!((&answer["created"], &answer["added"]), (&json!(false), &json!(true)));
    assert!(
        core.refused("POST", "/api/modules/smp/activate", json!({"version": "0".repeat(64)}))
            .await
            .contains("does not belong")
    );
    core.ok("POST", "/api/modules/smp/activate", json!({"version": second}))
        .await;
    assert!(
        core.refused("DELETE", &format!("/api/modules/smp/versions/{second}"), Value::Null)
            .await
            .contains("active")
    );
    core.ok("DELETE", &format!("/api/modules/smp/versions/{first}"), Value::Null)
        .await;
    let modules = core.ok("GET", "/api/modules", Value::Null).await;
    let m = modules.as_array().unwrap().iter().find(|m| m["name"] == "smp").unwrap();
    assert_eq!(
        (m["versions"].as_array().unwrap().len(), &m["active"]),
        (1, &json!(second))
    );
    assert_eq!(
        m["settings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == "MOTD")
            .unwrap()["value"],
        "Welcome"
    );

    // A node that is removed takes its servers with it: they end, and their bridges' tokens stop working.
    // On the node that comes after, the module begins anew.
    let spare = core.ok("POST", "/api/nodes", json!({"name": "node-2"})).await["id"]
        .as_str()
        .unwrap()
        .to_string();
    core.ok("POST", "/api/modules/smp/switch", json!({"on": false})).await;
    core.ok("PATCH", "/api/modules/smp", json!({"node": spare})).await;
    core.ok("POST", "/api/modules/smp/switch", json!({"on": true})).await;
    let on_spare = core.module("smp").await["instance"].as_str().unwrap().to_string();
    assert_ne!(on_spare, instance.to_string(), "a server on another node is a new one");
    core.ok("DELETE", &format!("/api/nodes/{spare}"), Value::Null).await;
    let instances = core.ok("GET", "/api/instances", Value::Null).await;
    let past = instances["history"].as_array().unwrap();
    let left = past.iter().find(|h| h["id"] == json!(on_spare)).unwrap();
    assert_eq!(left["end_reason"], "its node was removed");
    assert!(left["ended_at"].is_string(), "the server of a removed node has ended");
    let m = core.module("smp").await;
    assert_eq!((&m["instance"], &m["switched_on"]), (&Value::Null, &json!(false)));
    core.ok("POST", "/api/modules/smp/switch", json!({"on": true})).await;
    let m = core.module("smp").await;
    assert_eq!(m["node"], json!(node), "it takes the only node left");
    let instance: Uuid = m["instance"].as_str().unwrap().parse().unwrap();

    // Removing: a layer in use stays, a module takes its lobby setting with it, a node takes its token.
    assert!(
        core.refused("DELETE", "/api/modules/common", Value::Null)
            .await
            .contains("still use")
    );
    core.ok("DELETE", "/api/modules/smp", Value::Null).await;
    assert_eq!(core.ok("GET", "/api/settings", Value::Null).await["lobby"], Value::Null);
    let (_, answer) = core.sync(&token, vec![]).await;
    assert_eq!(
        answer["list"]["delete"],
        json!([instance]),
        "its folder goes to the trash on the node"
    );
    core.ok("DELETE", "/api/modules/common", Value::Null).await;
    assert!(names(&core.ok("GET", "/api/modules", Value::Null).await).is_empty());
    core.ok("DELETE", &format!("/api/nodes/{node}"), Value::Null).await;
    assert_eq!(
        core.sync(&token, vec![]).await.0,
        401,
        "a removed node's token no longer works"
    );
}
