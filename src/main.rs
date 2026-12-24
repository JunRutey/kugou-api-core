//! 独立运行入口：在 127.0.0.1 上启动酷狗 API 本地服务。
//!
//! 用法：
//!   kugou-api-core [--port <port>] [--data-dir <dir>]
//!
//! - `--port`：默认 0（随机端口）；固定端口占用时直接失败。
//! - `--data-dir`：设备身份（device_info.json）保存目录，默认系统临时目录下 kugou-api-core。
//! 服务只监听回环地址，账号凭证请随每个 HTTP 请求的 cookie 传入，不要在命令行里写 token。

use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

const USAGE: &str = "用法: kugou-api-core [--port <port>] [--data-dir <dir>]\n  --port <port>      监听端口（0 或省略表示随机端口，仅绑定 127.0.0.1）\n  --data-dir <dir>   设备身份缓存目录（默认：系统临时目录/kugou-api-core）";

fn main() -> ExitCode {
    let mut port: u16 = 0;
    let mut data_dir: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "--port" => {
                let Some(raw) = args.next() else {
                    eprintln!("--port 缺少数值\n{USAGE}");
                    return ExitCode::from(2);
                };
                match raw.parse::<u16>() {
                    Ok(value) => port = value,
                    Err(_) => {
                        eprintln!("--port 无效：{raw}\n{USAGE}");
                        return ExitCode::from(2);
                    }
                }
            }
            "--data-dir" => {
                let Some(raw) = args.next() else {
                    eprintln!("--data-dir 缺少路径\n{USAGE}");
                    return ExitCode::from(2);
                };
                data_dir = Some(PathBuf::from(raw));
            }
            other => {
                eprintln!("未知参数：{other}\n{USAGE}");
                return ExitCode::from(2);
            }
        }
    }

    let data_dir = data_dir.unwrap_or_else(|| std::env::temp_dir().join("kugou-api-core"));
    if let Err(error) = std::fs::create_dir_all(&data_dir) {
        eprintln!("无法创建 data-dir {}：{error}", data_dir.display());
        return ExitCode::FAILURE;
    }
    let data_dir = data_dir.to_string_lossy().into_owned();

    let Some(actual_port) = kugou_api_core::server::start(port, data_dir) else {
        eprintln!("本地服务启动失败（端口 {port}）");
        return ExitCode::FAILURE;
    };
    println!("kugou-api-core listening on http://127.0.0.1:{actual_port}");
    println!("默认概念版(lite)身份 appid=3116/clientver=11440；标准版选择：?identity=standard / X-Kugou-Platform: standard / cookie KUGOU_API_PLATFORM=standard；账号 cookie 随请求传入。Ctrl+C 退出。");

    loop {
        thread::sleep(Duration::from_secs(30));
        if !kugou_api_core::server::is_running() {
            eprintln!("本地服务已停止");
            return ExitCode::FAILURE;
        }
    }
}
