import { onBeforeUnmount, onMounted, shallowRef, type Component } from 'vue'
import { Bell } from 'pulsoicon-vue/icons/bell'
import { Bookmark } from 'pulsoicon-vue/icons/bookmark'
import { Coins } from 'pulsoicon-vue/icons/coins'
import { Eye } from 'pulsoicon-vue/icons/eye'
import { Flag } from 'pulsoicon-vue/icons/flag'
import { Star } from 'pulsoicon-vue/icons/star'
import PluginCount from './PluginCount.vue'

export interface TileContext { login: string; slot: number }
export interface TileAction { name: string; label: string; pressed: boolean; icon: Component; run: () => void }
export interface TileParts {
  tileClass?: string
  avatarClass?: string
  details?: string[]
  count?: { component: Component; props: Record<string, unknown> }
  action?: TileAction
}
interface Mark { mark: boolean; count: { text: string; strong: boolean } | null; details: string[]; debug: string[]; action: { label: string; pressed: boolean } | null }
interface Surface { id: string; icon: string; items: Record<string, Mark> }
interface Notice { id: string; text: string; tag: string | null }
declare global { interface Window { casterPluginPress?: (plugin: string, login: string) => void } }

const icons: Record<string, Component> = { bell: Bell, bookmark: Bookmark, coins: Coins, eye: Eye, flag: Flag, star: Star }
const surfaces = shallowRef<Surface[]>([])

window.addEventListener('cw-plugin-tiles', event => {
  const next = (event as CustomEvent<Surface>).detail
  const rest = surfaces.value.filter(surface => surface.id !== next.id)
  surfaces.value = Object.keys(next.items).length ? [...rest, next].sort((a, b) => a.id.localeCompare(b.id)) : rest
})

function marks(login: string) {
  return surfaces.value.flatMap(surface => Object.hasOwn(surface.items, login) ? [{ surface, mark: surface.items[login] }] : [])
}

export function surfaceParts({ login, slot }: TileContext): TileParts[] {
  if (!slot || !login) return []
  let counted = false
  return marks(login).map(({ surface, mark }) => {
    const icon = icons[surface.icon] ?? Star
    const count = mark.count && !counted ? { component: PluginCount, props: { icon, text: mark.count.text, strong: mark.count.strong } } : undefined
    counted ||= !!count
    return {
      tileClass: mark.mark ? 'plugin-mark' : undefined,
      avatarClass: mark.mark ? 'plugin-mark' : undefined,
      details: mark.details,
      count,
      action: mark.action ? { name: `plugin-action plugin-${surface.id}`, label: mark.action.label, pressed: mark.action.pressed, icon, run: () => window.casterPluginPress?.(surface.id, login) } : undefined,
    }
  })
}

export function surfaceStatus(login: string) {
  return marks(login).flatMap(({ mark }) => mark.debug)
}

export function usePluginNotices(notify: (text: string, options?: { status?: string }) => void, dismiss: (status: string) => void) {
  const handle = (event: Event) => {
    const { id, text, tag } = (event as CustomEvent<Notice>).detail
    const status = tag ? `plugin:${id}:${tag}` : undefined
    if (text) notify(text, { status })
    else if (status) dismiss(status)
  }
  onMounted(() => window.addEventListener('cw-plugin-notice', handle))
  onBeforeUnmount(() => window.removeEventListener('cw-plugin-notice', handle))
}
