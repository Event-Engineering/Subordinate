import { combineRgb } from '@companion-module/base'
import type ModuleInstance from './main.js'
import type { SubState } from './state.js'

type Flag = { type: 'boolean'; options: Record<string, never> }

export type FeedbacksSchema = {
	captioning: Flag
	captions_visible: Flag
	frozen: Flag
	test_pattern: Flag
	no_audio: Flag
	falling_behind: Flag
	connected: Flag
	latency_above: { type: 'boolean'; options: { ms: number } }
}

export const COLOURS = {
	white: combineRgb(255, 255, 255),
	black: combineRgb(0, 0, 0),
	grey: combineRgb(40, 42, 46),
	muted: combineRgb(150, 150, 150),
	live: combineRgb(200, 30, 30),
	ok: combineRgb(0, 140, 60),
	warn: combineRgb(230, 150, 0),
	info: combineRgb(30, 90, 200),
	test: combineRgb(120, 60, 170),
}

export function UpdateFeedbacks(self: ModuleInstance): void {
	const flag = (name: string, description: string, bgcolor: number, get: (s: SubState) => boolean) => ({
		name,
		description,
		type: 'boolean' as const,
		defaultStyle: { bgcolor, color: COLOURS.white },
		options: [],
		callback: () => get(self.state),
	})
	self.setFeedbackDefinitions({
		captioning: flag('Captioning', 'Subordinate is recognising speech and making captions', COLOURS.live, (s) => s.connected && s.captioning),
		captions_visible: flag(
			'Captions visible',
			'Captions are showing on the output (invert this for "captions hidden")',
			COLOURS.ok,
			(s) => s.connected && s.captions,
		),
		frozen: flag('Captions frozen', 'The captions on the output are held', COLOURS.info, (s) => s.connected && s.freeze),
		test_pattern: flag('Test pattern', 'The test pattern is on the output', COLOURS.test, (s) => s.connected && s.testpattern),
		no_audio: flag('No audio', 'Captioning, but no signal on the input', COLOURS.live, (s) => s.connected && s.noaudio),
		falling_behind: flag('Engine falling behind', 'The speech engine cannot keep up with real time', COLOURS.live, (s) => s.connected && s.behind),
		connected: flag('Connected', 'Subordinate is answering (invert this for an offline alarm)', COLOURS.ok, (s) => s.connected),
		latency_above: {
			name: 'Latency above',
			description: 'Speech-to-caption latency is above a threshold',
			type: 'boolean',
			defaultStyle: { bgcolor: COLOURS.warn, color: COLOURS.black },
			options: [{ id: 'ms', type: 'number', label: 'Threshold (ms)', default: 1000, min: 100, max: 10000 }],
			callback: (fb) => self.state.connected && self.state.captioning && self.state.latency > Number(fb.options.ms),
		},
	})
}
