use rtools_plugin_sdk::panel::PanelNode;
use rtools_plugin_sdk::wasm::WasmPanelHost;

pub mod codec_tools;
pub mod convert_tools;
pub mod crypto_tool;
pub mod diff_tool;
pub mod hash_tool;
pub mod json_tool;
pub mod jwt_tool;
pub mod qr_tool;
pub mod random_tool;
pub mod regex_tool;
pub mod text_tool;
pub mod time_tool;

pub trait Tool {
    fn on_enter(&mut self, _host: &mut WasmPanelHost) {}
    fn on_action(&mut self, _id: &str, _value: Option<&str>, _host: &mut WasmPanelHost) {}
    fn on_input_change(&mut self, _id: &str, _value: &str, _host: &mut WasmPanelHost) -> bool {
        false
    }
    fn on_tick(&mut self, _host: &mut WasmPanelHost) -> bool {
        false
    }
    fn on_drop_files(&mut self, _paths: &[String], _host: &mut WasmPanelHost) {}
    fn set_main_input(&mut self, _text: &str) -> bool {
        false
    }
    fn view(&self) -> PanelNode;
}
