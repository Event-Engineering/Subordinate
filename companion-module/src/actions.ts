import type ModuleInstance from './main.js'

type Mode = 'toggle' | 'on' | 'off'
type ModeAction = { options: { mode: Mode } }

export type ActionsSchema = {
	captioning: ModeAction
	captions: ModeAction
	freeze: ModeAction
	test_pattern: ModeAction
	clear: { options: Record<string, never> }
}

function modeOption(on: string, off: string) {
	return {
		id: 'mode' as const,
		type: 'dropdown' as const,
		label: 'Mode',
		default: 'toggle' as Mode,
		choices: [
			{ id: 'toggle' as Mode, label: 'Toggle' },
			{ id: 'on' as Mode, label: on },
			{ id: 'off' as Mode, label: off },
		],
	}
}

/** A state address with no argument toggles; 1 or 0 sets it. */
function modeArgs(mode: Mode): number[] {
	return mode === 'on' ? [1] : mode === 'off' ? [0] : []
}

export function UpdateActions(self: ModuleInstance): void {
	self.setActionDefinitions({
		captioning: {
			name: 'Captioning: start / stop',
			description: 'Start or stop speech recognition',
			options: [modeOption('Start', 'Stop')],
			callback: async (ev) => self.sendCommand('/subordinate/captioning', modeArgs(ev.options.mode)),
		},
		captions: {
			name: 'Captions: show / hide',
			description: 'Fade the captions in or out on the output. Recognition and the transcript carry on.',
			options: [modeOption('Show', 'Hide')],
			callback: async (ev) => self.sendCommand('/subordinate/captions', modeArgs(ev.options.mode)),
		},
		freeze: {
			name: 'Freeze captions',
			description: 'Hold the captions on screen',
			options: [modeOption('Freeze', 'Unfreeze')],
			callback: async (ev) => self.sendCommand('/subordinate/freeze', modeArgs(ev.options.mode)),
		},
		test_pattern: {
			name: 'Test pattern',
			description: 'Show the test pattern on the output (for lining up the keyer)',
			options: [modeOption('Show', 'Hide')],
			callback: async (ev) => self.sendCommand('/subordinate/testpattern', modeArgs(ev.options.mode)),
		},
		clear: {
			name: 'Clear captions',
			description: 'Clear the captions on the output now',
			options: [],
			callback: async () => self.sendCommand('/subordinate/clear', []),
		},
	})
}
