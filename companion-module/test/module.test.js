// Unit tests for the pieces that don't need Companion: run with `npm test` (builds first).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { encodeMessage, decodePacket } from '../dist/osc.js'
import { applyState, emptyState } from '../dist/state.js'
import { target } from '../dist/config.js'
import { overall, variableValues } from '../dist/variables.js'

test('OSC round trip: ints, floats, strings, booleans', () => {
	const b = encodeMessage('/subordinate/subscribe', ['Companion', 9100, 0.5, true])
	assert.equal(b.length % 4, 0)
	const [m] = decodePacket(b)
	assert.equal(m.address, '/subordinate/subscribe')
	assert.deepEqual(m.args, ['Companion', 9100, 0.5, true])
})

test('OSC: no-argument message and exact padding', () => {
	const b = encodeMessage('/subordinate/clear')
	// "/subordinate/clear" is 18 bytes + NUL -> 20; "," + NUL -> 4
	assert.equal(b.length, 24)
	assert.deepEqual(decodePacket(b), [{ address: '/subordinate/clear', args: [] }])
})

test('OSC: bundles are flattened', () => {
	const a = encodeMessage('/subordinate/state/captioning', [1])
	const c = encodeMessage('/subordinate/state/line', ['hello'])
	const head = Buffer.concat([Buffer.from('#bundle\0', 'ascii'), Buffer.alloc(8)])
	const el = (x) => {
		const n = Buffer.alloc(4)
		n.writeInt32BE(x.length)
		return Buffer.concat([n, x])
	}
	const msgs = decodePacket(Buffer.concat([head, el(a), el(c)]))
	assert.deepEqual(
		msgs.map((m) => m.address),
		['/subordinate/state/captioning', '/subordinate/state/line'],
	)
})

test('OSC: malformed input throws rather than returning junk', () => {
	assert.throws(() => decodePacket(Buffer.from('hello')))
	assert.throws(() => decodePacket(Buffer.from('/x\0\0,z\0\0', 'binary')))
})

test('state: applies flags, numbers and text; reports only real changes', () => {
	const st = emptyState()
	assert.equal(applyState(st, 'captioning', 1), 'captioning')
	assert.equal(applyState(st, 'captioning', 1), null)
	assert.equal(applyState(st, 'captions', 0), 'captions')
	assert.equal(applyState(st, 'latency', 640.4), 'latency')
	assert.equal(st.latency, 640)
	assert.equal(applyState(st, 'line', 'Welcome, everyone.'), 'line')
	assert.equal(applyState(st, 'something_new', 1), null)
	assert.equal(st.captioning, true)
	assert.equal(st.captions, false)
})

test('variables: overall state and latency text', () => {
	const st = emptyState()
	assert.equal(overall(st), 'Offline')
	st.connected = true
	assert.equal(overall(st), 'Stopped')
	st.captioning = true
	assert.equal(overall(st), 'Captioning')
	st.captions = false
	assert.equal(overall(st), 'Hidden')
	st.testpattern = true
	assert.equal(overall(st), 'Test pattern')
	assert.equal(variableValues(st).latency, '–')
	st.latency = 700
	assert.equal(variableValues(st).latency, '700 ms')
})

test('config: discovered device wins over manual fields', () => {
	assert.deepEqual(target({ bonjour_host: '192.168.1.40:9001', host: '10.0.0.1', port: 9000 }), { host: '192.168.1.40', port: 9001 })
	assert.deepEqual(target({ bonjour_host: null, host: ' 10.0.0.1 ', port: 9000 }), { host: '10.0.0.1', port: 9000 })
	assert.deepEqual(target({ bonjour_host: '[fe80::1]:9000', host: '', port: 9000 }), { host: 'fe80::1', port: 9000 })
	assert.deepEqual(target({ bonjour_host: 'showpc.local', host: '', port: 1 }), { host: 'showpc.local', port: 9000 })
})
