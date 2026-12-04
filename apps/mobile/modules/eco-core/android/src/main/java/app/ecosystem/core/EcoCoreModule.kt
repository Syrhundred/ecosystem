package app.ecosystem.core

import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition

/**
 * Мост между React Native и ядром на Rust.
 *
 * Пока это заготовка: она существует, чтобы проверить сборку — автолинковку
 * локального модуля, EAS поверх pnpm-монорепо и то, что в Expo Go модуль
 * отсутствует, а приложение продолжает работать. Ядро (foreground-сервис
 * и libeco_mobile.so) подключается следующим шагом.
 */
class EcoCoreModule : Module() {
  override fun definition() = ModuleDefinition {
    Name("EcoCore")

    // Снимок состояния и разовые уведомления. Подписка живёт не дольше
    // JS-контекста, поэтому UI дополнительно запрашивает снимок сам,
    // когда появляется на экране.
    Events("onState", "onEvent")

    Constants("version" to VERSION)

    Function("isRunning") { false }
  }

  private companion object {
    const val VERSION = "0.1.0"
  }
}
