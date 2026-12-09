// Windows 服务安装、卸载与 SCM 分派；非 Windows 返回退出码 6。
use crate::cli::error::{CliError, CliResult};
use crate::cli::{ServiceInstallArgs, ServiceNameArgs, ServiceRunArgs};

pub fn install(args: &ServiceInstallArgs) -> CliResult<()> {
    imp::install(args)
}

pub fn uninstall(args: &ServiceNameArgs) -> CliResult<()> {
    imp::uninstall(args)
}

pub fn run_dispatcher_foreground(args: ServiceRunArgs) -> CliResult<()> {
    imp::run_dispatcher_foreground(args)
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn install(_args: &ServiceInstallArgs) -> CliResult<()> {
        Err(CliError::service_failed("Windows 服务仅支持 Windows"))
    }

    pub fn uninstall(_args: &ServiceNameArgs) -> CliResult<()> {
        Err(CliError::service_failed("Windows 服务仅支持 Windows"))
    }

    pub fn run_dispatcher_foreground(_args: ServiceRunArgs) -> CliResult<()> {
        Err(CliError::service_failed("Windows 服务仅支持 Windows"))
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::OsString;
    use std::sync::OnceLock;
    use std::time::Duration;
    use windows_service::service::{
        ServiceAccess, ServiceAction, ServiceActionType, ServiceControl, ServiceControlAccept,
        ServiceErrorControl, ServiceExitCode, ServiceFailureActions, ServiceFailureResetPeriod,
        ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
    };
    use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
    use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
    use windows_service::{define_windows_service, service_dispatcher};

    const SERVICE_TYPE: ServiceType = ServiceType::OWN_PROCESS;
    static SERVICE_ARGS: OnceLock<ServiceRunArgs> = OnceLock::new();

    pub fn install(args: &ServiceInstallArgs) -> CliResult<()> {
        validate_name(&args.name)?;
        let run_dir = args
            .run_dir
            .clone()
            .unwrap_or_else(|| "C:\\ProgramData\\ai-automation".to_string());
        if !crate::fsutil::is_absolute_path(&run_dir) {
            return Err(CliError::usage("install-service 的 -c 必须是绝对路径"));
        }
        let exe = std::env::current_exe()
            .map_err(|e| CliError::service_failed(format!("获取当前程序路径失败: {}", e)))?;
        register_event_source(&exe);
        let manager = ServiceManager::local_computer(
            None::<&str>,
            ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
        )
        .map_err(map_err)?;

        let launch = vec![
            OsString::from("service"),
            OsString::from("--name"),
            OsString::from(&args.name),
            OsString::from("-c"),
            OsString::from(&run_dir),
            OsString::from("--host"),
            OsString::from(args.host.as_deref().unwrap_or("127.0.0.1")),
            OsString::from("--port"),
            OsString::from(args.port.unwrap_or(7878).to_string()),
        ];
        let info = ServiceInfo {
            name: OsString::from(&args.name),
            display_name: OsString::from("AI Automation"),
            service_type: SERVICE_TYPE,
            start_type: ServiceStartType::AutoStart,
            error_control: ServiceErrorControl::Normal,
            executable_path: exe,
            launch_arguments: launch,
            dependencies: vec![],
            account_name: None,
            account_password: None,
        };
        let service = manager
            .create_service(&info, ServiceAccess::CHANGE_CONFIG)
            .map_err(map_err)?;
        let _ = service.set_description("AI Automation 工作流编排服务");
        let _ = service.update_failure_actions(ServiceFailureActions {
            reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(86400)),
            reboot_msg: None,
            command: None,
            actions: Some(vec![
                ServiceAction { action_type: ServiceActionType::Restart, delay: Duration::from_secs(5) },
                ServiceAction { action_type: ServiceActionType::Restart, delay: Duration::from_secs(10) },
                ServiceAction { action_type: ServiceActionType::Restart, delay: Duration::from_secs(30) },
            ]),
        });
        println!("服务已安装: {} (运行目录 {})", args.name, run_dir);
        Ok(())
    }

    pub fn uninstall(args: &ServiceNameArgs) -> CliResult<()> {
        validate_name(&args.name)?;
        let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
            .map_err(map_err)?;
        let service = manager
            .open_service(&args.name, ServiceAccess::STOP | ServiceAccess::DELETE | ServiceAccess::QUERY_STATUS)
            .map_err(map_err)?;
        if let Ok(status) = service.query_status() {
            if status.current_state != ServiceState::Stopped {
                let _ = service.stop();
                for _ in 0..50 {
                    std::thread::sleep(Duration::from_millis(200));
                    if let Ok(s) = service.query_status() {
                        if s.current_state == ServiceState::Stopped {
                            break;
                        }
                    }
                }
            }
        }
        service.delete().map_err(map_err)?;
        drop(service);
        let mut gone = false;
        for _ in 0..10 {
            if manager
                .open_service(&args.name, ServiceAccess::QUERY_STATUS)
                .is_err()
            {
                gone = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        if !gone {
            return Err(CliError::service_failed(format!(
                "服务已标记删除但 5 秒内仍可打开: {}",
                args.name
            )));
        }
        println!("服务已卸载: {}", args.name);
        Ok(())
    }

    pub fn run_dispatcher_foreground(args: ServiceRunArgs) -> CliResult<()> {
        validate_name(&args.name)?;
        if SERVICE_ARGS.set(args.clone()).is_err() {
            return Err(CliError::service_failed("服务参数已初始化"));
        }
        service_dispatcher::start(args.name.as_str(), ffi_service_main).map_err(map_err)?;
        Ok(())
    }

    define_windows_service!(ffi_service_main, service_main);

    fn service_main(_arguments: Vec<OsString>) {
        if let Err(e) = run_service() {
            event_log(1002, &format!("服务致命错误: {}", e.message));
        }
    }

    fn run_service() -> CliResult<()> {
        let args = SERVICE_ARGS
            .get()
            .cloned()
            .ok_or_else(|| CliError::service_failed("缺少服务参数"))?;
        let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
        let (done_tx, done_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let status_slot: std::sync::Arc<std::sync::Mutex<Option<service_control_handler::ServiceStatusHandle>>> =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let handler_slot = status_slot.clone();
        let handler = move |ev| -> ServiceControlHandlerResult {
            match ev {
                ServiceControl::Stop | ServiceControl::Shutdown => {
                    if let Ok(g) = handler_slot.lock() {
                        if let Some(h) = g.as_ref() {
                            let _ = h.set_service_status(ServiceStatus {
                                service_type: SERVICE_TYPE,
                                current_state: ServiceState::StopPending,
                                controls_accepted: ServiceControlAccept::empty(),
                                exit_code: ServiceExitCode::Win32(0),
                                checkpoint: 1,
                                wait_hint: Duration::from_secs(30),
                                process_id: None,
                            });
                        }
                    }
                    let _ = stop_tx.send(true);
                    ServiceControlHandlerResult::NoError
                }
                ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
                _ => ServiceControlHandlerResult::NotImplemented,
            }
        };
        let status = service_control_handler::register(args.name.as_str(), handler).map_err(map_err)?;
        *status_slot.lock().map_err(|_| CliError::service_failed("服务状态锁中毒"))? = Some(status);
        status
            .set_service_status(ServiceStatus {
                service_type: SERVICE_TYPE,
                current_state: ServiceState::Running,
                controls_accepted: ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
                exit_code: ServiceExitCode::Win32(0),
                checkpoint: 0,
                wait_hint: Duration::default(),
                process_id: None,
            })
            .map_err(map_err)?;
        event_log(1000, "服务已启动");

        let run_dir = args.run_dir.clone().unwrap_or_else(|| std::path::PathBuf::from("C:\\ProgramData\\ai-automation"));
        let global = crate::cli::GlobalArgs {
            run_dir: Some(run_dir),
            base_url: None,
            port: args.port,
            host: args.host.clone(),
            static_dir: None,
        };
        let worker = std::thread::spawn(move || {
            let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
                Ok(rt) => rt,
                Err(e) => {
                    let _ = done_tx.send(Err(format!("创建运行时失败: {}", e)));
                    return;
                }
            };
            let r = rt.block_on(crate::daemon::run_service(global, stop_rx));
            let _ = done_tx.send(r.map_err(|e| e.message));
        });

        let result = loop {
            match done_rx.recv_timeout(Duration::from_secs(3600)) {
                Ok(r) => break r,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    break Err("服务工作线程意外断开".to_string())
                }
            }
        };
        let status_handle = status_slot
            .lock()
            .map_err(|_| CliError::service_failed("服务状态锁中毒"))?
            .take()
            .ok_or_else(|| CliError::service_failed("服务状态句柄缺失"))?;
        let exit_code = match &result {
            Ok(()) => 0,
            _ => 1,
        };
        let _ = status_handle.set_service_status(ServiceStatus {
            service_type: SERVICE_TYPE,
            current_state: ServiceState::Stopped,
            controls_accepted: ServiceControlAccept::empty(),
            exit_code: ServiceExitCode::Win32(exit_code),
            checkpoint: 0,
            wait_hint: Duration::default(),
            process_id: None,
        });
        let _ = worker.join();
        match result {
            Ok(()) => {
                event_log(1001, "服务已停止");
                Ok(())
            }
            Err(e) => Err(CliError::service_failed(e)),
        }
    }

    fn register_event_source(exe: &std::path::Path) {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::System::Registry::{
            RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_WRITE,
            REG_DWORD, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE,
        };

        let key_path: Vec<u16> = "SYSTEM\\CurrentControlSet\\Services\\EventLog\\Application\\ai-automation\0"
            .encode_utf16()
            .collect();
        let mut key: HKEY = std::ptr::null_mut();
        let rc = unsafe {
            RegCreateKeyExW(
                HKEY_LOCAL_MACHINE,
                key_path.as_ptr(),
                0,
                std::ptr::null_mut(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                std::ptr::null(),
                &mut key,
                std::ptr::null_mut(),
            )
        };
        if rc != 0 {
            return;
        }
        let exe_w: Vec<u16> = exe.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let message_file: Vec<u16> = "EventMessageFile\0".encode_utf16().collect();
        let types_name: Vec<u16> = "TypesSupported\0".encode_utf16().collect();
        let types: u32 = 7;
        unsafe {
            RegSetValueExW(
                key,
                message_file.as_ptr(),
                0,
                REG_EXPAND_SZ,
                exe_w.as_ptr() as *const u8,
                (exe_w.len() * 2) as u32,
            );
            RegSetValueExW(
                key,
                types_name.as_ptr(),
                0,
                REG_DWORD,
                &types as *const u32 as *const u8,
                std::mem::size_of::<u32>() as u32,
            );
            RegCloseKey(key);
        }
    }

    fn validate_name(name: &str) -> CliResult<()> {
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(CliError::usage("服务名只允许字母、数字、下划线、连字符"));
        }
        Ok(())
    }

    fn map_err(e: windows_service::Error) -> CliError {
        CliError::service_failed(format!("Windows 服务操作失败: {}", e))
    }

    fn event_log(id: u32, msg: &str) {
        use windows_sys::Win32::System::EventLog::{
            DeregisterEventSource, RegisterEventSourceW, ReportEventW, EVENTLOG_ERROR_TYPE,
            EVENTLOG_INFORMATION_TYPE,
        };
        let source: Vec<u16> = "ai-automation\0".encode_utf16().collect();
        let text: Vec<u16> = format!("{}\0", msg).encode_utf16().collect();
        let ptrs = [text.as_ptr()];
        unsafe {
            let h = RegisterEventSourceW(std::ptr::null(), source.as_ptr());
            if h.is_null() {
                return;
            }
            let ty = if id == 1002 { EVENTLOG_ERROR_TYPE } else { EVENTLOG_INFORMATION_TYPE };
            ReportEventW(h, ty, 0, id, std::ptr::null_mut(), 1, 0, ptrs.as_ptr(), std::ptr::null());
            DeregisterEventSource(h);
        }
    }
}
