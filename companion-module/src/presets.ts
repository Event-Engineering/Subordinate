import type { CompanionPresetDefinitions, CompanionPresetSection } from '@companion-module/base'
import type ModuleInstance from './main.js'
import type { ModuleSchema } from './main.js'
import { COLOURS } from './feedbacks.js'

const HOLD_MS = 1000

/**
 * Ready-made buttons. They follow the app's own safety habits: a single press can never take
 * captions off air or put the test pattern up; those need the button held for a second.
 */
export function UpdatePresets(self: ModuleInstance): void {
	const v = (name: string) => `$(${self.label}:${name})`
	const base = { size: 'auto' as const, color: COLOURS.white, bgcolor: COLOURS.grey, show_topbar: false }

	const presets: CompanionPresetDefinitions<ModuleSchema> = {
		captioning: {
			type: 'simple',
			name: 'Start captioning / hold to stop',
			notes: 'Press to start captioning. While captioning, hold for one second to stop.',
			keywords: ['start', 'stop', 'run', 'live'],
			style: { ...base, text: 'START\\nCAPTIONS' },
			steps: [
				{
					down: [],
					up: [{ actionId: 'captioning', options: { mode: 'on' } }],
					[HOLD_MS]: { options: { runWhileHeld: true }, actions: [{ actionId: 'captioning', options: { mode: 'off' } }] },
				},
			],
			feedbacks: [{ feedbackId: 'captioning', options: {}, style: { bgcolor: COLOURS.live, color: COLOURS.white, text: 'CAPTIONING\\nhold to stop' } }],
		},
		captions: {
			type: 'simple',
			name: 'Hide / show captions',
			notes: 'Fades the captions out or back in. Recognition and the transcript carry on while hidden.',
			keywords: ['hide', 'show', 'blank', 'fade'],
			style: { ...base, text: 'HIDE\\nCAPTIONS' },
			steps: [{ down: [{ actionId: 'captions', options: { mode: 'toggle' } }], up: [] }],
			feedbacks: [
				{
					feedbackId: 'captions_visible',
					options: {},
					isInverted: true,
					style: { bgcolor: COLOURS.warn, color: COLOURS.black, text: 'SHOW\\nCAPTIONS' },
				},
			],
		},
		freeze: {
			type: 'simple',
			name: 'Freeze captions',
			keywords: ['hold', 'pause'],
			style: { ...base, text: 'FREEZE' },
			steps: [{ down: [{ actionId: 'freeze', options: { mode: 'toggle' } }], up: [] }],
			feedbacks: [{ feedbackId: 'frozen', options: {}, style: { bgcolor: COLOURS.info, color: COLOURS.white, text: 'FROZEN' } }],
		},
		clear: {
			type: 'simple',
			name: 'Clear captions',
			keywords: ['wipe', 'reset'],
			style: { ...base, text: 'CLEAR' },
			steps: [{ down: [{ actionId: 'clear', options: {} }], up: [] }],
			feedbacks: [],
		},
		test_pattern: {
			type: 'simple',
			name: 'Test pattern: hold to show, press to hide',
			notes: 'Hold for one second to put the test pattern on the output; press to take it off.',
			keywords: ['bars', 'key', 'lineup'],
			style: { ...base, text: 'TEST\\nPATTERN\\n(hold)', size: '14' },
			steps: [
				{
					down: [],
					up: [{ actionId: 'test_pattern', options: { mode: 'off' } }],
					[HOLD_MS]: { options: { runWhileHeld: true }, actions: [{ actionId: 'test_pattern', options: { mode: 'on' } }] },
				},
			],
			feedbacks: [{ feedbackId: 'test_pattern', options: {}, style: { bgcolor: COLOURS.test, color: COLOURS.white, text: 'TEST\\nPATTERN\\nON' } }],
		},
		status: {
			type: 'simple',
			name: 'Status',
			notes: 'What Subordinate is doing, with the latency. Red while captioning, purple for the test pattern, dark when offline.',
			keywords: ['state', 'tally'],
			style: { ...base, text: `${v('state')}\\n${v('latency')}`, size: '14' },
			steps: [{ down: [], up: [] }],
			feedbacks: [
				{ feedbackId: 'captioning', options: {}, style: { bgcolor: COLOURS.live } },
				{ feedbackId: 'test_pattern', options: {}, style: { bgcolor: COLOURS.test } },
				{ feedbackId: 'connected', options: {}, isInverted: true, style: { bgcolor: COLOURS.black, color: COLOURS.muted } },
			],
		},
		latency: {
			type: 'simple',
			name: 'Latency',
			notes: 'Speech to caption. Amber above 1 s, red above 2 s.',
			keywords: ['delay', 'lag'],
			style: { ...base, text: `LATENCY\\n${v('latency')}`, size: '14' },
			steps: [{ down: [], up: [] }],
			feedbacks: [
				{ feedbackId: 'latency_above', options: { ms: 1000 }, style: { bgcolor: COLOURS.warn, color: COLOURS.black } },
				{ feedbackId: 'latency_above', options: { ms: 2000 }, style: { bgcolor: COLOURS.live, color: COLOURS.white } },
			],
		},
		no_audio: {
			type: 'simple',
			name: 'Audio alarm',
			notes: 'Turns red when Subordinate is captioning but hears nothing.',
			keywords: ['alarm', 'signal', 'input', 'microphone'],
			style: { ...base, text: 'AUDIO', color: COLOURS.muted },
			steps: [{ down: [], up: [] }],
			feedbacks: [{ feedbackId: 'no_audio', options: {}, style: { bgcolor: COLOURS.live, color: COLOURS.white, text: 'NO\\nAUDIO' } }],
		},
		falling_behind: {
			type: 'simple',
			name: 'Engine alarm',
			notes: 'Turns red when the speech engine cannot keep up with real time.',
			keywords: ['alarm', 'cpu', 'slow'],
			style: { ...base, text: 'ENGINE', color: COLOURS.muted },
			steps: [{ down: [], up: [] }],
			feedbacks: [{ feedbackId: 'falling_behind', options: {}, style: { bgcolor: COLOURS.live, color: COLOURS.white, text: 'ENGINE\\nBEHIND' } }],
		},
		offline: {
			type: 'simple',
			name: 'Connection alarm',
			notes: 'Turns red when Subordinate stops answering.',
			keywords: ['alarm', 'network', 'offline'],
			style: { ...base, text: `SUB\\n${v('uptime')}`, size: '14', color: COLOURS.muted },
			steps: [{ down: [], up: [] }],
			feedbacks: [{ feedbackId: 'connected', options: {}, isInverted: true, style: { bgcolor: COLOURS.live, color: COLOURS.white, text: 'SUB\\nOFFLINE' } }],
		},
		last_line: {
			type: 'simple',
			name: 'Last caption line',
			notes: 'The most recent caption line, for a confidence monitor on a large surface.',
			keywords: ['text', 'transcript', 'confidence'],
			style: { ...base, text: v('last_line'), size: '7', alignment: 'left:top' },
			steps: [{ down: [], up: [] }],
			feedbacks: [],
		},
	}

	const structure: CompanionPresetSection<ModuleSchema>[] = [
		{
			id: 'subordinate',
			name: 'Subordinate',
			description: 'Drag these onto a page. Holding is needed to stop captioning or show the test pattern, so a stray press cannot take captions off air.',
			definitions: [
				{
					id: 'control',
					name: 'Control',
					type: 'simple',
					presets: ['captioning', 'captions', 'freeze', 'clear', 'test_pattern'],
				},
				{
					id: 'status',
					name: 'Status and alarms',
					type: 'simple',
					presets: ['status', 'latency', 'no_audio', 'falling_behind', 'offline', 'last_line'],
				},
			],
		},
	]

	self.setPresetDefinitions(structure, presets)
}
