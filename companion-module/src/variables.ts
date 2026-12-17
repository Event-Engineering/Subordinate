import type ModuleInstance from './main.js'
import type { SubState } from './state.js'

export type VariablesSchema = {
	connected: boolean
	captioning: boolean
	captions_visible: boolean
	frozen: boolean
	test_pattern: boolean
	no_audio: boolean
	falling_behind: boolean
	latency_ms: number
	latency: string
	state: string
	engine: string
	engine_status: string
	last_line: string
	uptime: string
	version: string
}

export function UpdateVariableDefinitions(self: ModuleInstance): void {
	self.setVariableDefinitions({
		connected: { name: 'Connected to Subordinate' },
		captioning: { name: 'Captioning (recognising speech)' },
		captions_visible: { name: 'Captions visible on the output' },
		frozen: { name: 'Captions frozen' },
		test_pattern: { name: 'Test pattern showing' },
		no_audio: { name: 'No audio while captioning' },
		falling_behind: { name: 'Engine falling behind' },
		latency_ms: { name: 'Latency, speech to caption (ms, 0 = none yet)' },
		latency: { name: 'Latency as text, e.g. "640 ms"' },
		state: { name: 'Overall state: Offline, Stopped, Captioning, Hidden, Frozen, Test pattern' },
		engine: { name: 'Speech engine in use' },
		engine_status: { name: 'Engine status' },
		last_line: { name: 'Last caption line' },
		uptime: { name: 'Subordinate uptime (h:mm:ss)' },
		version: { name: 'Subordinate version' },
	})
}

export function overall(st: SubState): string {
	if (!st.connected) return 'Offline'
	if (st.testpattern) return 'Test pattern'
	if (!st.captioning) return 'Stopped'
	if (!st.captions) return 'Hidden'
	if (st.freeze) return 'Frozen'
	return 'Captioning'
}

export function variableValues(st: SubState): VariablesSchema {
	return {
		connected: st.connected,
		captioning: st.captioning,
		captions_visible: st.captions,
		frozen: st.freeze,
		test_pattern: st.testpattern,
		no_audio: st.noaudio,
		falling_behind: st.behind,
		latency_ms: st.latency,
		latency: st.latency > 0 ? `${st.latency} ms` : '–',
		state: overall(st),
		engine: st.engine,
		engine_status: st.status,
		last_line: st.line,
		uptime: st.uptime,
		version: st.version,
	}
}
