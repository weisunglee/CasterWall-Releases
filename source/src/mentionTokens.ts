import type { Media } from './ChatLine.vue'

const cjk = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}]/u

export function splitMentions(text: string, names?: ReadonlySet<string>): Media[] {
  const parts: Media[] = []
  let start = 0
  for (const match of text.matchAll(/(?:^|[\s([{"'，。！？、：；（「『【《,!?;]|[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}])([@＠][\p{L}\p{M}\p{N}_]+)(?![\p{L}\p{M}\p{N}_@＠])/gu)) {
    const candidate = match[1]
    const index = match.index + match[0].length - candidate.length
    const afterCjk = cjk.test(match[0].slice(0, -candidate.length))
    if (afterCjk && /^[a-z0-9_-]+(?:\.[a-z0-9-]+)+/i.test(text.slice(index + 1))) continue
    const characters = Array.from(candidate.slice(1))
    let end = Math.min(characters.length, 25)
    while (end > 0 &&
        (!names?.has(characters.slice(0, end).join('').toLowerCase()) ||
          /^[a-z0-9_]$/i.test(characters[end] ?? ''))) end--
    if (end === 0) {
      if (afterCjk && /^[a-z0-9_]+$/i.test(candidate.slice(1))) continue
      if (characters.length > 25) continue
      end = characters.length
    }
    const token = candidate[0] + characters.slice(0, end).join('')
    if (start < index) parts.push({ text: text.slice(start, index) })
    parts.push({ text: token, mention: true })
    start = index + token.length
  }
  if (start < text.length) parts.push({ text: text.slice(start) })
  return parts
}
