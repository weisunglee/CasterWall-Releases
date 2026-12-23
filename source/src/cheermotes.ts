type Scales = Record<string, string>
type Variants = Partial<Record<'light' | 'dark', Partial<Record<'static' | 'animated', Scales>>>>
interface Tier { min_bits: number; color: string; images: Variants }
export interface Cheermote { prefix: string; tiers: Tier[] }
export interface CheerToken { prefix: string; bits: number; tier: number }
export interface Cheer { name: string; amount: number; tier: Tier }

export function exactCheer(token: CheerToken, catalog: Cheermote[]): Cheer | undefined {
  const entry = catalog.find(row => row.prefix.toLowerCase() === token.prefix.toLowerCase())
  const tier = entry?.tiers.find(row => row.min_bits === token.tier)
  if (entry && tier) return { name: entry.prefix, amount: token.bits, tier }
}

export function splitCheers(text: string, catalog: Cheermote[], before: string, after: string) {
  const parts: { text: string; cheer?: Cheer }[] = []
  let start = 0
  for (const match of text.matchAll(/(?<![\p{L}\p{N}\p{M}\p{Pc}])[a-z0-9]+[0-9](?![\p{L}\p{N}\p{M}\p{Pc}])/giu)) {
    const [token] = match
    if (match.index === 0 && /[\p{L}\p{N}\p{M}\p{Pc}]$/u.test(before)) continue
    if (match.index + token.length === text.length && /^[\p{L}\p{N}\p{M}\p{Pc}]/u.test(after)) continue
    const lower = token.toLowerCase()
    const entry = catalog.reduce<Cheermote | undefined>((best, row) =>
      lower.startsWith(row.prefix.toLowerCase()) && /^[0-9]+$/.test(token.slice(row.prefix.length))
        && (!best || row.prefix.length > best.prefix.length) ? row : best, undefined)
    if (!entry) continue
    const amount = Number(token.slice(entry.prefix.length))
    if (!Number.isSafeInteger(amount) || amount < 1) continue
    const tier = entry.tiers.reduce<Tier | undefined>((best, candidate) =>
      candidate.min_bits <= amount && (!best || candidate.min_bits > best.min_bits) ? candidate : best, undefined)
    if (!tier) continue
    if (start < match.index) parts.push({ text: text.slice(start, match.index) })
    parts.push({ text: token, cheer: { name: entry.prefix, amount, tier } })
    start = match.index + token.length
  }
  if (start < text.length) parts.push({ text: text.slice(start) })
  return parts
}

export function cheerImage(tier: Tier, theme: 'light' | 'dark', format: 'static' | 'animated') {
  const images = tier.images[theme]?.[format]
  const variants = ['1', '1.5', '2', '3', '4'].flatMap(scale => {
    const url = images?.[scale]
    return /^https:\/\/(?:d3aqoihi2n8ty8\.cloudfront\.net\/actions\/|static-cdn\.jtvnw\.net\/)[A-Za-z0-9_./%-]+$/.test(url ?? '')
      ? [{url: url!, scale}] : []
  })
  return { src: variants[0]?.url, srcset: variants.map(({url, scale}) => `${url} ${scale}x`).join(', ') }
}
