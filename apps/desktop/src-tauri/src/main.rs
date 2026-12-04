// В релизе на Windows не открываем консольное окно. Не удаляйте!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    ecosystem_desktop_lib::run()
}
