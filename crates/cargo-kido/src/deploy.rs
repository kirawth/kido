//! `cargo kido deploy`.

use std::path::Path;

use crate::{Result, project};

const DOCKERFILE: &str = "\
FROM rust:1-slim AS build
WORKDIR /app
COPY . .
RUN cargo build --release --locked

FROM debian:stable-slim
COPY --from=build /app/target/release/{{name}} /usr/local/bin/{{name}}
USER nobody
CMD [\"{{name}}\"]
";

const COMPOSE: &str = "\
services:
  bot:
    build: .
    restart: unless-stopped
    # Docker waits this long before it kills the bot, which leaves Discord properly in that time.
    stop_grace_period: 30s
    env_file: .env
";

const SYSTEMD: &str = "\
[Unit]
Description={{name}}, a Discord bot
After=network-online.target
Wants=network-online.target

[Service]
ExecStart=/usr/local/bin/{{name}}
EnvironmentFile=/etc/{{name}}.env
DynamicUser=yes
Restart=on-failure
RestartSec=10
TimeoutStopSec=30
NoNewPrivileges=yes
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes

[Install]
WantedBy=multi-user.target
";

const FLY: &str = "\
app = \"{{name}}\"
kill_signal = \"SIGTERM\"
kill_timeout = \"30s\"

# A bot needs no address, because it connects to Discord itself.
[deploy]
  strategy = \"immediate\"

[[vm]]
  memory = \"256mb\"
  cpu_kind = \"shared\"
  cpus = 1
";

pub fn run(target: &str) -> Result {
    let root = project::root()?;
    write(&root, &project::name(&root)?, target)
}

pub fn write(root: &Path, name: &str, target: &str) -> Result {
    let fill = |text: &str| text.replace("{{name}}", name);
    let docker = || {
        if root.join("Dockerfile").exists() {
            return Ok(());
        }
        project::write(root, "Dockerfile", &fill(DOCKERFILE))?;
        if root.join(".dockerignore").exists() {
            Ok(())
        } else {
            project::write(root, ".dockerignore", "target\n.env\n.git\n")
        }
    };
    match target {
        "docker" => {
            docker()?;
            println!("\nBuild and start it:\n  docker build -t {name} .\n  docker run --env-file .env {name}");
        }
        "compose" => {
            docker()?;
            project::write(root, "compose.yaml", &fill(COMPOSE))?;
            println!("\nStart it:\n  docker compose up --detach --build");
        }
        "systemd" => {
            project::write(root, &format!("{name}.service"), &fill(SYSTEMD))?;
            println!("\nOn the server:\n  put target/release/{name} into /usr/local/bin");
            println!("  put the token into /etc/{name}.env as DISCORD_TOKEN=..., and run chmod 600 on it");
            println!("  put {name}.service into /etc/systemd/system\n  sudo systemctl enable --now {name}");
        }
        "fly" => {
            docker()?;
            project::write(root, "fly.toml", &fill(FLY))?;
            println!(
                "\nStart it:\n  fly launch --copy-config --no-deploy\n  fly secrets set DISCORD_TOKEN=...\n  fly deploy --ha=false"
            );
        }
        _ => return Err(format!("`{target}` is not known. Use docker, compose, systemd or fly").into()),
    }
    Ok(())
}
