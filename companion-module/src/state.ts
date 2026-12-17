/** What Subordinate last reported, kept up to date from its /subordinate/state/* messages. */
export interface SubState {
	connected: boolean
	captioning: boolean
	captions: boolean
	freeze: boolean
	testpattern: boolean
	noaudio: boolean
	behind: boolean
	latency: number
	engine: string
	status: string
	line: string
	uptime: string
	version: string
}

export function emptyState(): SubState {
	return {
		connected: false,
		captioning: false,
		captions: true,
		freeze: false,
		testpattern: false,
		noaudio: false,
		behind: false,
		latency: 0,
		engine: '',
		status: '',
		line: '',
		uptime: '',
		version: '',
	}
}

const FLAGS = ['captioning', 'captions', 'freeze', 'testpattern', 'noaudio', 'behind'] as const
const TEXTS = ['engine', 'status', 'line', 'uptime', 'version'] as const

/**
 * Apply one state message. Returns the field name if it changed, otherwise null.
 * Unknown names are ignored, so newer Subordinate versions can add fields.
 */
export function applyState(st: SubState, name: string, arg: unknown): keyof SubState | null {
	if ((FLAGS as readonly string[]).includes(name)) {
		const v = typeof arg === 'number' ? arg !== 0 : typeof arg === 'boolean' ? arg : String(arg) === '1'
		const k = name as (typeof FLAGS)[number]
		if (st[k] === v) return null
		st[k] = v
		return k
	}
	if (name === 'latency') {
		const v = Math.round(Number(arg) || 0)
		if (st.latency === v) return null
		st.latency = v
		return 'latency'
	}
	if ((TEXTS as readonly string[]).includes(name)) {
		const v = String(arg ?? '')
		const k = name as (typeof TEXTS)[number]
		if (st[k] === v) return null
		st[k] = v
		return k
	}
	return null
}
