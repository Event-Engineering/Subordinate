/**
 * Minimal OSC 1.0 encoding and decoding: enough for Subordinate's messages (int, float, string,
 * true/false, and bundles). Hand-written so the module has no native dependencies.
 */

export type OscArg = number | string | boolean | bigint | null
export interface OscMessage {
	address: string
	args: OscArg[]
}

function pad4(n: number): number {
	return (n + 3) & ~3
}

function encodeString(s: string): Buffer {
	const raw = Buffer.from(s, 'utf8')
	const out = Buffer.alloc(pad4(raw.length + 1))
	raw.copy(out)
	return out
}

/** Encode one message. Whole numbers go as int32, other numbers as float32. */
export function encodeMessage(address: string, args: (number | string | boolean)[] = []): Buffer {
	let tags = ','
	const parts: Buffer[] = []
	for (const a of args) {
		if (typeof a === 'string') {
			tags += 's'
			parts.push(encodeString(a))
		} else if (typeof a === 'boolean') {
			tags += a ? 'T' : 'F'
		} else if (Number.isInteger(a)) {
			tags += 'i'
			const b = Buffer.alloc(4)
			b.writeInt32BE(a)
			parts.push(b)
		} else {
			tags += 'f'
			const b = Buffer.alloc(4)
			b.writeFloatBE(a)
			parts.push(b)
		}
	}
	return Buffer.concat([encodeString(address), encodeString(tags), ...parts])
}

function readString(buf: Buffer, at: number): [string, number] {
	const end = buf.indexOf(0, at)
	if (end < 0) throw new Error('unterminated OSC string')
	return [buf.toString('utf8', at, end), pad4(end + 1)]
}

/** Decode a packet into its messages (bundles are flattened). Throws on malformed data. */
export function decodePacket(buf: Buffer): OscMessage[] {
	if (buf.length >= 8 && buf.toString('ascii', 0, 8) === '#bundle\0') {
		const out: OscMessage[] = []
		let at = 16 // "#bundle\0" + 8-byte time tag
		while (at + 4 <= buf.length) {
			const size = buf.readInt32BE(at)
			at += 4
			if (size <= 0 || at + size > buf.length) throw new Error('bad OSC bundle element')
			out.push(...decodePacket(buf.subarray(at, at + size)))
			at += size
		}
		return out
	}
	let [address, at] = readString(buf, 0)
	if (!address.startsWith('/')) throw new Error('not an OSC message')
	if (at >= buf.length) return [{ address, args: [] }]
	let tags: string
	;[tags, at] = readString(buf, at)
	const args: OscArg[] = []
	for (const t of tags.slice(1)) {
		switch (t) {
			case 'i':
				args.push(buf.readInt32BE(at))
				at += 4
				break
			case 'f':
				args.push(buf.readFloatBE(at))
				at += 4
				break
			case 'h':
				args.push(buf.readBigInt64BE(at))
				at += 8
				break
			case 'd':
				args.push(buf.readDoubleBE(at))
				at += 8
				break
			case 's':
			case 'S': {
				let s: string
				;[s, at] = readString(buf, at)
				args.push(s)
				break
			}
			case 'T':
				args.push(true)
				break
			case 'F':
				args.push(false)
				break
			case 'N':
			case 'I':
				args.push(null)
				break
			default:
				throw new Error(`unsupported OSC type tag '${t}'`)
		}
	}
	return [{ address, args }]
}
