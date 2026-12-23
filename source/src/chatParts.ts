import { splitMentions } from './mentionTokens'
import type { Pinned } from './PinnedMessage.vue'
import { exactCheer, splitCheers, type Cheermote } from './cheermotes'
import { splitLinks } from './chatLinks'
import type { Line, Media } from './ChatLine.vue'

import type { CommunityMembers } from './chatUsers'

export interface ProfileRoom {
  community?: CommunityMembers
  actor?: string
  official_pins?: Pinned[] | null
  phase: string
  broadcaster: string
  lines: Line[]
  history?: Record<string, Line[]>
  badges: Record<string, string>
  cheermotes?: Cheermote[]
  catalog?: Record<string, string>
}

type Message = Pick<Line, 'text' | 'fragments' | 'bits'>

export function twitchImage(id: string) {
  return `https://static-cdn.jtvnw.net/emoticons/v2/${encodeURIComponent(id)}/default/dark/3.0`
}

export function historyEmotes(lines: Message[], emotes: {name:string; id:string}[] = []) {
  const known = new Map<string, string>()
  for (const {name,id} of emotes) {
    if (/^[a-zA-Z0-9_]{1,100}$/.test(id)) known.set(name,twitchImage(id))
  }
  for (const line of lines) {
    for (const {text,image} of line.fragments ?? []) {
      const id = image?.match(/^https:\/\/static-cdn\.jtvnw\.net\/emoticons\/v2\/([a-zA-Z0-9_]{1,100})\/(?:animated|static|default)\/dark\/3\.0$/)?.[1]
      if (id) known.set(text,twitchImage(id))
    }
  }
  return known
}

function messageFragments(line: Message): Media[] {
  if (!line.fragments?.length) return [{ text: line.text, parse_codes: true }]
  if (line.fragments.length === 1) return line.fragments
  const parts: Media[] = []
  for (const part of line.fragments) {
    const previous = parts.at(-1)
    if (previous && !previous.mention_user && !part.mention_user && !previous.image && !part.image && !previous.cheermote && !part.cheermote && /\S$/u.test(previous.text) && /^\S/u.test(part.text)) {
      parts[parts.length - 1] = { text: previous.text + part.text, parse_codes: previous.parse_codes || part.parse_codes }
    } else parts.push(part)
  }
  return parts
}

export function chatParts(line: Message, catalog?: Record<string, string>, known?: Map<string,string>, cheermotes?: Cheermote[], mentionNames?: ReadonlySet<string>): Media[] {
  function resolveText(text: string) {
    return text.split(/(\s+)/u).filter(Boolean).map(text => ({
      text, image: known?.get(text) ?? (catalog && Object.hasOwn(catalog, text) ? catalog[text] : undefined),
    }))
  }
  const hasExactCheers = line.fragments?.some(part => part.cheermote)
  let offset = 0
  const parts = messageFragments(line).flatMap(part => {
    if (part.mention_user) {
      offset += part.text.length
      return [{ ...part, mention: true }]
    }
    if (part.cheermote) {
      offset += part.text.length
      return [{ text: part.text, cheer: line.bits && cheermotes ? exactCheer(part.cheermote, cheermotes) : undefined }]
    }
    if (part.image) {
      offset += part.text.length
      return [part]
    }
    return splitLinks(part.text).flatMap<Media>(piece => {
      const start = offset
      offset += piece.text.length
      if (piece.href) return [piece]
      const tokens = line.bits && !hasExactCheers && cheermotes?.length
        ? splitCheers(piece.text, cheermotes, line.text.slice(Math.max(0, start - 2), start), line.text.slice(offset, offset + 2))
        : [piece]
      return tokens.flatMap<Media>(token => ('cheer' in token && token.cheer) || !part.parse_codes ? [token] : resolveText(token.text))
    })
  })
  return parts.flatMap(part => part.mention || part.image || part.cheer || part.href || !/[@＠]/u.test(part.text) ? [part] : splitMentions(part.text, mentionNames))
}

export function replyParts(body: string, parent?: Pick<Line, 'text' | 'fragments' | 'deleted'>, catalog?: Record<string, string>, known?: Map<string, string>) {
  const parts = parent?.fragments?.length && !parent.deleted && parent.text === body
    ? chatParts(parent, catalog)
    : chatParts({text: body}, catalog, known)
  return parts.map(({text, image, fallback}) => ({text, image, fallback}))
}
