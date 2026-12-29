import { ref } from 'vue'

export const frameLinkHosts = ref<string[]>([])
if (typeof window !== 'undefined') {
  frameLinkHosts.value = window.casterFrameLinkHosts ?? []
  window.addEventListener('cw-frame-link-hosts', event => {
    frameLinkHosts.value = (event as CustomEvent<string[]>).detail
  })
}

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

export function frameLink(href: string) {
  const url = new URL(href)
  return url.protocol === 'https:' && frameLinkHosts.value.includes(url.hostname)
}

const reservedClipPaths = new Set(['embed', 'create'])

export function clipSlug(href: string) {
  let url: URL
  try { url = new URL(href) } catch { return }
  if (!['http:', 'https:'].includes(url.protocol) || url.port || url.username || url.password) return
  const path = url.pathname.replace(/\/$/, '')
  if (url.hostname === 'clips.twitch.tv') {
    const slug = path === '/embed' && url.searchParams.getAll('clip').length === 1
      ? url.searchParams.get('clip')
      : path.match(/^\/([a-z0-9_-]{1,128})$/i)?.[1]
    if (slug && /^[a-z0-9_-]{1,128}$/i.test(slug) && !reservedClipPaths.has(slug.toLowerCase())) return slug
  }
  if (['www.twitch.tv', 'm.twitch.tv', 'twitch.tv'].includes(url.hostname)) {
    const slug = path.match(/^\/[a-zA-Z0-9_]{1,25}\/clip\/([a-zA-Z0-9_-]{1,128})$/)?.[1]
    if (slug && !reservedClipPaths.has(slug.toLowerCase())) return slug
  }
}

export function clipChannelLogin(href: string) {
  const url = new URL(href)
  return url.hostname === 'clips.twitch.tv' ? '' : url.pathname.split('/')[1].toLowerCase()
}

export function keepClipLinkFocus(event: MouseEvent, href: string) {
  if (event.button === 0 && !event.ctrlKey && !event.metaKey && clipSlug(href)) event.preventDefault()
}

export function firstClip(text: string) {
  if (!/twitch\.tv/i.test(text)) return
  for (const { href } of splitLinks(text)) {
    if (!href) continue
    const slug = clipSlug(href)
    if (slug) return { slug, href }
  }
}

export interface ClipPreview {
  title: string
  channel: string
  channelId?: string
  duration?: number | null
}

export interface WallClip {
  slug: string
  login: string
  url: string
  preview?: ClipPreview
}

declare global {
  interface Window {
    casterFrameLinkHosts?: string[]
    casterGuestLink?: (url: string, playClip?: boolean, playFrame?: boolean) => void
  }
}

export function browseChatLink(login: string, url: string) {
  if (window.casterGuestLink) window.casterGuestLink(url)
  else window.casterLiveChat?.({ action: 'link', login, url })
}

export function openChatLinkInBrowser(event: MouseEvent, login: string | undefined, url: string) {
  if (event.isTrusted && login) browseChatLink(login, url)
}

const openedFromContext = new WeakSet<EventTarget>()

function clearClipContext(event: Event) {
  if (event.currentTarget) openedFromContext.delete(event.currentTarget)
}

export function openClipContextMenu(event: MouseEvent, login: string | undefined, url: string) {
  if (!event.isTrusted || !event.ctrlKey || event.button !== 0 || !login || (!clipSlug(url) && !frameLink(url))) return
  event.preventDefault()
  event.stopPropagation()
  if (event.currentTarget) {
    openedFromContext.add(event.currentTarget)
    event.currentTarget.addEventListener('pointerdown', clearClipContext, {once:true})
  }
  browseChatLink(login, url)
}

export function openChatLink(event: MouseEvent, login: string | undefined, url: string, preview?: ClipPreview) {
  if (!event.isTrusted || !login) return
  if (event.ctrlKey && event.detail > 0 && event.currentTarget && openedFromContext.delete(event.currentTarget)) return
  if (event.ctrlKey || event.metaKey) return browseChatLink(login, url)
  if (clipSlug(url)) {
    if (window.casterGuestLink) window.casterGuestLink(url, true)
    else window.casterLiveChat?.({ action: 'link', login, url, play_clip: true, preview })
  } else {
    if (window.casterGuestLink) window.casterGuestLink(url, false, true)
    else window.casterLiveChat?.({ action: 'link', login, url, play_frame: true })
  }
}
