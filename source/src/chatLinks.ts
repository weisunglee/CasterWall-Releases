function followsChatLabel(prefix: string) {
  const token = prefix.split(/\s/u).at(-1)!
  if (/[a-z0-9_]:|[.@?#]/i.test(token)) return false
  return /^(?:[^/\\]|[)）][/\\])*\p{Script=Han}:$/u.test(token)
}

export function splitLinks(text: string) {
  const parts: { text: string; href?: string }[] = []
  let start = 0
  for (const match of text.matchAll(/(?:https?:\/\/|www\.|(?:clips|m)\.twitch\.tv\/)[^\s<>"\\，。！？、；：「」『』（）【】…]+/giu)) {
    const index = match.index!
    const previous = text[index - 1]
    if (previous === ':') {
      if (!followsChatLabel(text.slice(0, index))) continue
      const address = match[0].replace(/^https?:\/\//i, '')
      if (/^[^/?#]*(?:@|:\/\/)/.test(address)) continue
    } else if (previous && /[a-z0-9_@./]/i.test(previous)) continue
    const label = match[0].replace(/[.,!?:;'\]\}]+$/u, '').replace(/\)+$/u, tail =>
      tail.slice(0, Math.max(0, match[0].split('(').length - match[0].slice(0, -tail.length).split(')').length)))
    const value = /^(?:www\.|(?:clips|m)\.twitch\.tv\/)/i.test(label) ? 'https://' + label : label
    if (!/^https?:\/\/[^/]/i.test(value)) continue
    try {
      const url = new URL(value)
      if (!url.hostname || url.username || url.password || url.href.length > 3072) continue
      if (start < index) parts.push({ text: text.slice(start, index) })
      parts.push({ text: label, href: url.href })
      start = index + label.length
    } catch {}
  }
  if (start < text.length) parts.push({ text: text.slice(start) })
  return parts
}

const reservedClipPaths = new Set(['embed', 'create'])

export function clipSlug(href: string) {
  const url = new URL(href)
  if (!['http:', 'https:'].includes(url.protocol) || url.port || url.username || url.password) return
  const path = url.pathname.replace(/\/$/, '')
  if (url.hostname === 'clips.twitch.tv') {
    const slug = path.match(/^\/([a-z0-9_-]{1,128})$/i)?.[1]
    if (slug && !reservedClipPaths.has(slug.toLowerCase())) return slug
  }
  if (['www.twitch.tv', 'm.twitch.tv', 'twitch.tv'].includes(url.hostname)) {
    const slug = path.match(/^\/[a-zA-Z0-9_]{1,25}\/clip\/([a-zA-Z0-9_-]{1,128})$/)?.[1]
    if (slug && !reservedClipPaths.has(slug.toLowerCase())) return slug
  }
}

export function firstClip(text: string) {
  if (!/twitch\.tv/i.test(text)) return
  for (const { href } of splitLinks(text)) {
    if (!href) continue
    const slug = clipSlug(href)
    if (slug) return { slug, href }
  }
}

declare global {
  interface Window { casterGuestLink?: (url: string) => void }
}

export function openChatLink(event: MouseEvent, login: string | undefined, url: string) {
  if (!event.isTrusted || !login) return
  if (window.casterGuestLink) window.casterGuestLink(url)
  else window.casterLiveChat?.({ action: 'link', login, url })
}
