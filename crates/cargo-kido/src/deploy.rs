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
    # Shows whether the bot is connected. Needs `.plugin(Monitor::new(\"0.0.0.0:9000\"))` in the bot.
    # healthcheck:
    #   test: [\"CMD\", \"bash\", \"-c\", \"exec 3<>/dev/tcp/127.0.0.1/9000 && printf 'GET /ready HTTP/1.0\\\\r\\\\n\\\\r\\\\n' >&3 && head -n 1 <&3 | grep -q 200\"]
    #   interval: 30s
    #   start_period: 60s
";

const KUBERNETES: &str = "\
apiVersion: apps/v1
kind: Deployment
metadata:
  name: {{name}}
spec:
  replicas: 1
  # The old bot stops before the new one starts, or both would answer. Remove this if the bot has a cluster.
  strategy:
    type: Recreate
  selector:
    matchLabels: { app: {{name}} }
  template:
    metadata:
      labels: { app: {{name}} }
    spec:
      # The bot leaves Discord properly in this time.
      terminationGracePeriodSeconds: 30
      automountServiceAccountToken: false
      containers:
        - name: bot
          image: {{name}}:latest
          env:
            - name: DISCORD_TOKEN
              valueFrom:
                secretKeyRef: { name: {{name}}, key: token }
          securityContext:
            runAsNonRoot: true
            runAsUser: 65534
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: { drop: [ALL] }
          resources:
            requests: { cpu: 50m, memory: 64Mi }
            limits: { memory: 256Mi }
          # These need `.plugin(Monitor::new(\"0.0.0.0:9000\"))` in the bot.
          # livenessProbe:
          #   httpGet: { path: /live, port: 9000 }
          #   periodSeconds: 20
          # readinessProbe:
          #   httpGet: { path: /ready, port: 9000 }
          #   periodSeconds: 10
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
        "kubernetes" => {
            docker()?;
            project::write(root, "kubernetes.yaml", &fill(KUBERNETES))?;
            println!("\nBuild the image, push it, and write its address into kubernetes.yaml. Then:");
            println!("  kubectl create secret generic {name} --from-literal=token=...");
            println!("  kubectl apply -f kubernetes.yaml");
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
        _ => return Err(format!("`{target}` is not known. Use docker, compose, kubernetes, systemd or fly").into()),
    }
    Ok(())
}
