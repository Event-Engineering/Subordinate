import { Regex, type SomeCompanionConfigField } from '@companion-module/base'

export type ModuleConfig = {
	bonjour_host: string | null
	host: string
	port: number
}

export const DEFAULT_PORT = 9000

export function GetConfigFields(): SomeCompanionConfigField[] {
	return [
		{
			type: 'static-text',
			id: 'info',
			label: 'Setup',
			width: 12,
			value:
				'Pick Subordinate from the list if it appears (it announces itself on the network), or choose Manual and enter the address shown in Subordinate under Settings → App → Companion. Nothing needs setting in Subordinate.',
		},
		{
			type: 'bonjour-device',
			id: 'bonjour_host',
			label: 'Subordinate',
			width: 12,
			disableAutoExpression: true,
		},
		{
			type: 'textinput',
			id: 'host',
			label: 'IP address',
			width: 8,
			default: '127.0.0.1',
			regex: Regex.HOSTNAME,
			isVisibleExpression: '!$(options:bonjour_host)',
		},
		{
			type: 'number',
			id: 'port',
			label: 'OSC port',
			width: 4,
			min: 1,
			max: 65535,
			default: DEFAULT_PORT,
			isVisibleExpression: '!$(options:bonjour_host)',
		},
	]
}

/** The address to talk to: the discovered device ("host:port") if one is picked, else the manual fields. */
export function target(config: ModuleConfig): { host: string; port: number } {
	const picked = (config.bonjour_host ?? '').trim()
	if (picked) {
		const i = picked.lastIndexOf(':')
		const port = i > 0 ? Number(picked.slice(i + 1)) : NaN
		if (Number.isInteger(port) && port > 0 && port < 65536) {
			return { host: picked.slice(0, i).replace(/^\[|\]$/g, ''), port }
		}
		return { host: picked, port: DEFAULT_PORT }
	}
	return { host: (config.host || '127.0.0.1').trim(), port: Number(config.port) || DEFAULT_PORT }
}
