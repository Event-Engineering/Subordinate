import type { CompanionStaticUpgradeScript } from '@companion-module/base'
import type { ModuleConfig } from './config.js'

/** Upgrade scripts run in order on saved connections; once released, never remove one. */
export const UpgradeScripts: CompanionStaticUpgradeScript<ModuleConfig>[] = []
