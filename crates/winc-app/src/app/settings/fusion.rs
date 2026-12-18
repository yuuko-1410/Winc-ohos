//! HarmonyOS 融合开发引擎的设置页：读取、保存 SSH 配置并测试连接。

use super::*;

#[cfg(target_env = "ohos")]
impl App {
    /// 返回融合开发引擎设置项当前的值。
    pub(crate) fn fusion_field_value(&self, setting: Setting) -> Option<String> {
        let config = crate::load_fusion_config();
        let host = config
            .as_ref()
            .map(|config| config.host.clone())
            .filter(|host| !host.is_empty())
            .unwrap_or_else(|| crate::ohos_fusion::DEFAULT_HOST.to_owned());
        let port = config
            .as_ref()
            .map(|config| config.port.clone())
            .filter(|port| !port.is_empty())
            .unwrap_or_else(|| crate::ohos_fusion::DEFAULT_PORT.to_owned());
        match setting {
            Setting::FusionHost => Some(host),
            Setting::FusionPort => Some(port),
            Setting::FusionUsername => config.map(|config| config.username),
            Setting::FusionPassword => config.map(|config| config.password),
            Setting::FusionRunOnConnect => config.map(|config| config.run_on_connect),
            _ => None,
        }
    }

    /// 保存融合开发引擎的一个设置项。第一次保存任一连接项后即启用 SSH 终端。
    pub(crate) fn fusion_set_field(&mut self, setting: Setting, value: Option<String>) {
        let mut config = crate::load_fusion_config().unwrap_or_else(|| crate::FusionConfig {
            mode: "ssh".to_owned(),
            host: crate::ohos_fusion::DEFAULT_HOST.to_owned(),
            port: crate::ohos_fusion::DEFAULT_PORT.to_owned(),
            ..Default::default()
        });
        if config.host.trim().is_empty() {
            config.host = crate::ohos_fusion::DEFAULT_HOST.to_owned();
        }
        if config.port.trim().is_empty() {
            config.port = crate::ohos_fusion::DEFAULT_PORT.to_owned();
        }
        match setting {
            Setting::FusionHost => {
                config.host = value
                    .filter(|value| !value.is_empty())
                    .unwrap_or_else(|| crate::ohos_fusion::DEFAULT_HOST.to_owned());
            }
            Setting::FusionPort => {
                config.port = value
                    .filter(|value| !value.is_empty())
                    .unwrap_or_else(|| crate::ohos_fusion::DEFAULT_PORT.to_owned());
            }
            Setting::FusionUsername => config.username = value.unwrap_or_default(),
            Setting::FusionPassword => config.password = value.unwrap_or_default(),
            Setting::FusionRunOnConnect => config.run_on_connect = value.unwrap_or_default(),
            _ => return,
        }
        config.mode = "ssh".to_owned();
        if crate::save_fusion_config(&config) {
            self.ohos_apply_terminal_config();
        }
        self.request_redraw();
    }

    /// 使用当前设置测试与融合开发引擎的连接。
    pub(crate) fn fusion_test(&mut self) {
        let host = self.fusion_field_value(Setting::FusionHost).unwrap_or_default();
        let port = self.fusion_field_value(Setting::FusionPort).unwrap_or_default();
        let user = self
            .fusion_field_value(Setting::FusionUsername)
            .unwrap_or_default();
        let password = self
            .fusion_field_value(Setting::FusionPassword)
            .unwrap_or_default();
        if host.trim().is_empty() || user.trim().is_empty() {
            self.flash("请填写 IP 地址和用户名");
            return;
        }
        if crate::ohos_fusion::testing() {
            self.flash("正在测试连接...");
            return;
        }
        self.flash("正在测试连接...");
        crate::ohos_fusion::start_test(&host, &port, &user, &password);
    }
}

#[cfg(not(target_env = "ohos"))]
impl App {
    /// 返回融合开发引擎设置项当前的值（仅 HarmonyOS 支持）。
    pub(crate) fn fusion_field_value(&self, _setting: Setting) -> Option<String> {
        None
    }

    /// 保存融合开发引擎的一个设置项（仅 HarmonyOS 支持）。
    pub(crate) fn fusion_set_field(&mut self, _setting: Setting, _value: Option<String>) {}

    /// 测试与融合开发引擎的连接（仅 HarmonyOS 支持）。
    pub(crate) fn fusion_test(&mut self) {}
}
