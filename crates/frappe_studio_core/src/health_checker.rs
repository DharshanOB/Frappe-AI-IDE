use std::fs;
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use chrono::Utc;

use crate::pilot::locate_pilot;
use crate::runtime_resolver::which_binary;
use crate::types::{HealthItem, HealthItemStatus, HealthReport, HostEnvironment};

pub fn detect_host_environment() -> HostEnvironment {
    #[cfg(target_os = "macos")]
    {
        return HostEnvironment::MacOs;
    }
    #[cfg(target_os = "windows")]
    {
        return HostEnvironment::Windows;
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(version) = fs::read_to_string("/proc/version") {
            let lower = version.to_ascii_lowercase();
            if lower.contains("microsoft") || lower.contains("wsl") {
                return HostEnvironment::Wsl2;
            }
        }
        HostEnvironment::Linux
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        HostEnvironment::Linux
    }
}

pub fn check_health() -> HealthReport {
    let environment = detect_host_environment();
    let pilot_install = locate_pilot();
    let has_pilot = pilot_install.is_some();
    let has_bench = which_binary("bench").is_some();

    let pilot_item = match pilot_install {
        Some(install) => {
            let version = read_tool_version(&install.executable, &["--version"]);
            HealthItem {
                id: "pilot".to_string(),
                label: "Frappe Pilot CLI".to_string(),
                required: true,
                status: HealthItemStatus::Ok,
                version,
                detail: Some(install.executable.display().to_string()),
                guidance: None,
            }
        }
        None => HealthItem {
            id: "pilot".to_string(),
            label: "Frappe Pilot CLI".to_string(),
            required: !has_bench,
            status: if has_bench {
                HealthItemStatus::Warning
            } else {
                HealthItemStatus::Missing
            },
            version: None,
            detail: Some("`pilot` not found on PATH or in ~/pilot/bin.".to_string()),
            guidance: Some(
                "Install Frappe Pilot with `curl -fsSL https://raw.githubusercontent.com/frappe/pilot/develop/install.sh | bash`."
                    .to_string(),
            ),
        },
    };

    let bench_item = check_cli_tool(
        "bench",
        "Legacy Bench CLI (fallback)",
        !has_pilot && has_bench,
        &["--version"],
        "Optional fallback for legacy benches: `uv tool install frappe-bench`.",
    );

    let items = vec![
        pilot_item,
        bench_item,
        check_redis_binary(),
        check_mariadb(environment),
        check_cli_tool(
            "uv",
            "uv (Python manager)",
            false,
            &["--version"],
            "Install uv (`curl -LsSf https://astral.sh/uv/install.sh | sh`) for per-bench Python versions.",
        ),
        check_cli_tool(
            "fnm",
            "fnm (Node manager)",
            false,
            &["--version"],
            "Install fnm (`curl -fsSL https://fnm.vercel.app/install | bash`) for per-bench Node versions.",
        ),
        check_cli_tool(
            "python3",
            "Python 3",
            true,
            &["--version"],
            "Install Python 3.12+ (or use `uv python install`).",
        ),
        check_cli_tool(
            "node",
            "Node.js",
            true,
            &["--version"],
            "Install Node.js 20+ (or use `fnm install 24`).",
        ),
        check_cli_tool(
            "git",
            "Git",
            true,
            &["--version"],
            "Install Git via your system package manager.",
        ),
    ];

    HealthReport {
        environment,
        checked_at: Utc::now().to_rfc3339(),
        items,
    }
}

fn check_cli_tool(
    binary: &str,
    label: &str,
    required: bool,
    version_args: &[&str],
    guidance: &str,
) -> HealthItem {
    let Some(path) = which_binary(binary) else {
        return HealthItem {
            id: binary.to_string(),
            label: label.to_string(),
            required,
            status: if required {
                HealthItemStatus::Missing
            } else {
                HealthItemStatus::Warning
            },
            version: None,
            detail: Some(format!("`{binary}` not found on PATH.")),
            guidance: Some(guidance.to_string()),
        };
    };

    let version = read_tool_version(&path, version_args);
    HealthItem {
        id: binary.to_string(),
        label: label.to_string(),
        required,
        status: HealthItemStatus::Ok,
        version,
        detail: Some(path.display().to_string()),
        guidance: None,
    }
}

fn check_redis_binary() -> HealthItem {
    // Each bench starts its own isolated redis-server instances on per-bench ports
    // (11000+N / 13000+N), so we only verify the redis-server binary is installed.
    check_cli_tool(
        "redis-server",
        "Redis Server (binary)",
        true,
        &["--version"],
        "Install `redis-server` (`sudo apt install redis-server` or `brew install redis`).",
    )
}

fn check_mariadb(environment: HostEnvironment) -> HealthItem {
    let tcp_addr: SocketAddr = ([127, 0, 0, 1], 3306).into();
    let tcp_reachable = TcpStream::connect_timeout(&tcp_addr, Duration::from_millis(400)).is_ok();
    let socket_paths = [
        Path::new("/run/mysqld/mysqld.sock"),
        Path::new("/var/run/mysqld/mysqld.sock"),
        Path::new("/tmp/mysql.sock"),
    ];
    let socket_present = socket_paths.iter().any(|path| path.exists());

    if tcp_reachable || socket_present {
        let detail = if tcp_reachable {
            "Reachable on 127.0.0.1:3306".to_string()
        } else {
            "Unix socket detected".to_string()
        };
        let version = which_binary("mariadb")
            .or_else(|| which_binary("mysql"))
            .and_then(|binary| read_tool_version(&binary, &["--version"]));
        return HealthItem {
            id: "mariadb".to_string(),
            label: "MariaDB".to_string(),
            required: true,
            status: HealthItemStatus::Ok,
            version,
            detail: Some(detail),
            guidance: None,
        };
    }

    let guidance = match environment {
        HostEnvironment::MacOs => "Start MariaDB with `brew services start mariadb`.",
        HostEnvironment::Linux | HostEnvironment::Wsl2 => {
            "Start MariaDB with `sudo service mariadb start` or `sudo systemctl start mariadb`."
        }
        HostEnvironment::Windows => "Start MariaDB inside your WSL2 distribution.",
    };

    HealthItem {
        id: "mariadb".to_string(),
        label: "MariaDB".to_string(),
        required: true,
        status: HealthItemStatus::Offline,
        version: None,
        detail: Some("Not reachable on 127.0.0.1:3306 or standard Unix socket.".to_string()),
        guidance: Some(guidance.to_string()),
    }
}

fn read_tool_version(binary: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new(binary).args(args).output().ok()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let first_line = stdout
        .lines()
        .chain(stderr.lines())
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    Some(first_line.chars().take(80).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_report_includes_expected_core_checks() {
        let report = check_health();
        let ids: Vec<&str> = report.items.iter().map(|item| item.id.as_str()).collect();
        assert!(ids.contains(&"pilot"));
        assert!(ids.contains(&"bench"));
        assert!(ids.contains(&"redis-server"));
        assert!(ids.contains(&"mariadb"));
        assert!(ids.contains(&"python3"));
        assert!(ids.contains(&"node"));
        assert!(ids.contains(&"git"));
        assert!(!report.checked_at.is_empty());
    }
}
