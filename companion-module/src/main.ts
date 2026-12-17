import { InstanceBase, InstanceStatus, UDPHelper, type SomeCompanionConfigField } from '@companion-module/base'
import { GetConfigFields, target, type ModuleConfig } from './config.js'
import { UpdateVariableDefinitions, variableValues, type VariablesSchema } from './variables.js'
import { UpgradeScripts } from './upgrades.js'
import { UpdateActions, type ActionsSchema } from './actions.js'
import { UpdateFeedbacks, type FeedbacksSchema } from './feedbacks.js'
import { UpdatePresets } from './presets.js'
import { decodePacket, encodeMessage } from './osc.js'
import { applyState, emptyState, type SubState } from './state.js'

export type ModuleSchema = {
	config: ModuleConfig
	secrets: undefined
	actions: ActionsSchema
	feedbacks: FeedbacksSchema
	variables: VariablesSchema
}

export { UpgradeScripts }

/** Subordinate forgets a subscriber after 60 s; renew well inside that. */
const RENEW_MS = 15_000
/** It sends the full state every 5 s, so this long without a word means it has gone. */
const OFFLINE_MS = 12_000

const FEEDBACK_FOR: Partial<Record<keyof SubState, keyof FeedbacksSchema>> = {
	connected: 'connected',
	captioning: 'captioning',
	captions: 'captions_visible',
	freeze: 'frozen',
	testpattern: 'test_pattern',
	noaudio: 'no_audio',
	behind: 'falling_behind',
	latency: 'latency_above',
}

export default class ModuleInstance extends InstanceBase<ModuleSchema> {
	config!: ModuleConfig
	state: SubState = emptyState()
	private udp: UDPHelper | null = null
	private renewTimer: NodeJS.Timeout | null = null
	private watchdog: NodeJS.Timeout | null = null
	private lastHeard = 0
	private label_ = ''

	constructor(internal: unknown) {
		super(internal)
	}

	async init(config: ModuleConfig): Promise<void> {
		this.config = config
		UpdateActions(this)
		UpdateFeedbacks(this)
		UpdateVariableDefinitions(this)
		this.refreshPresets()
		this.publish()
		this.connect()
	}

	async destroy(): Promise<void> {
		this.disconnect(true)
	}

	async configUpdated(config: ModuleConfig): Promise<void> {
		this.config = config
		this.refreshPresets() // the connection label is in the presets' variable references
		this.connect()
	}

	getConfigFields(): SomeCompanionConfigField[] {
		return GetConfigFields()
	}

	/** Send a command; Subordinate's reply comes back as state. */
	async sendCommand(address: string, args: (number | string)[]): Promise<void> {
		if (!this.udp) {
			this.log('warn', `Not connected: ${address} not sent`)
			return
		}
		try {
			await this.udp.sendAsync(encodeMessage(address, args))
		} catch (e) {
			this.log('error', `Send failed: ${(e as Error).message}`)
		}
	}

	private refreshPresets(): void {
		if (this.label_ !== this.label) {
			this.label_ = this.label
			UpdatePresets(this)
		}
	}

	private connect(): void {
		this.disconnect(false)
		const { host, port } = target(this.config)
		if (!host) {
			this.updateStatus(InstanceStatus.BadConfig, 'Pick Subordinate or enter its address')
			return
		}
		this.updateStatus(InstanceStatus.Connecting, `${host}:${port}`)
		let udp: UDPHelper
		try {
			udp = new UDPHelper(host, port)
		} catch (e) {
			this.updateStatus(InstanceStatus.UnknownError, (e as Error).message)
			return
		}
		this.udp = udp
		udp.on('error', (err) => {
			this.log('debug', `UDP: ${err.message}`)
		})
		udp.on('data', (msg) => this.receive(msg))
		udp.on('listening', () => this.subscribe())
		this.subscribe()
		this.renewTimer = setInterval(() => this.subscribe(), RENEW_MS)
		this.watchdog = setInterval(() => this.checkAlive(), 1000)
	}

	private disconnect(sayGoodbye: boolean): void {
		if (this.renewTimer) clearInterval(this.renewTimer)
		if (this.watchdog) clearInterval(this.watchdog)
		this.renewTimer = this.watchdog = null
		if (this.udp) {
			if (sayGoodbye) {
				try {
					this.udp.send(encodeMessage('/subordinate/unsubscribe'))
				} catch {
					// closing anyway
				}
			}
			this.udp.destroy()
			this.udp = null
		}
		this.setConnected(false)
	}

	private subscribe(): void {
		try {
			this.udp?.send(encodeMessage('/subordinate/subscribe', ['Companion']))
		} catch (e) {
			this.log('debug', `subscribe: ${(e as Error).message}`)
		}
	}

	private checkAlive(): void {
		if (this.state.connected && Date.now() - this.lastHeard > OFFLINE_MS) {
			const { host, port } = target(this.config)
			this.setConnected(false)
			this.updateStatus(InstanceStatus.ConnectionFailure, `No reply from ${host}:${port}`)
			this.log('warn', `Subordinate at ${host}:${port} stopped answering`)
		}
	}

	private setConnected(on: boolean): void {
		if (this.state.connected === on) return
		this.state.connected = on
		if (!on) {
			const keep = this.state
			this.state = { ...emptyState(), version: keep.version, engine: keep.engine }
		}
		this.publish()
		this.checkAllFeedbacks()
	}

	private receive(msg: Buffer): void {
		let msgs
		try {
			msgs = decodePacket(msg)
		} catch (e) {
			this.log('debug', `Ignoring malformed packet: ${(e as Error).message}`)
			return
		}
		const changed = new Set<keyof FeedbacksSchema>()
		let any = false
		for (const m of msgs) {
			const prefix = '/subordinate/state/'
			if (!m.address.startsWith(prefix)) continue
			this.lastHeard = Date.now()
			if (!this.state.connected) {
				this.setConnected(true)
				const { host, port } = target(this.config)
				this.updateStatus(InstanceStatus.Ok, `${host}:${port}`)
				this.log('info', `Connected to Subordinate at ${host}:${port}`)
			}
			const field = applyState(this.state, m.address.slice(prefix.length), m.args[0])
			if (field) {
				any = true
				const fb = FEEDBACK_FOR[field]
				if (fb) changed.add(fb)
			}
		}
		if (any) this.publish()
		if (changed.size) {
			const [first, ...rest] = [...changed]
			this.checkFeedbacks(first, ...rest)
		}
	}

	private publish(): void {
		this.setVariableValues(variableValues(this.state))
	}
}
