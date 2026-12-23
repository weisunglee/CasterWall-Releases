<script setup lang="ts">
import { t } from './i18n'
import { computed, nextTick, onMounted, onBeforeUnmount, ref, watch } from 'vue'
import { Info } from 'pulsoicon-vue/icons/info'
import { Monitor } from 'pulsoicon-vue/icons/monitor'
import { CalendarClock } from 'pulsoicon-vue/icons/calendar-clock'
import { Users } from 'pulsoicon-vue/icons/users'
import { Check } from 'pulsoicon-vue/icons/check'
import { ChevronRight } from 'pulsoicon-vue/icons/chevron-right'
import { wallName } from './wallNames'
import { menu, offer, walls } from './contextMenu'

const wallSubmenu = computed(() => !!menu.value?.login && !!window.casterSendWall && walls.value.length > 1)
const icons = { 'About':Info, 'Add stream':Monitor, 'Open message history':CalendarClock }
const panel = ref<HTMLElement>()
const expanded = ref<'walls' | 'groups'>()
const groupTrigger = ref<HTMLButtonElement>()
const wallTrigger = ref<HTMLButtonElement>()
const currentTrigger = () => expanded.value === 'walls' ? wallTrigger.value : groupTrigger.value
const submenu = ref<HTMLElement>()
async function expand(which: 'walls' | 'groups', focus = false) {
  if (which === 'walls' && !wallSubmenu.value) return
  expanded.value = which
  await nextTick()
  const child = submenu.value
  const button = currentTrigger()
  const parent = panel.value
  if (!child || !button || !parent) return
  const rect = parent.getBoundingClientRect()
  child.style.maxWidth = Math.max(100,rect.left,innerWidth - rect.right) + 'px'
  const width = child.offsetWidth
  const height = child.offsetHeight
  const left = rect.right + width <= innerWidth ? rect.right : rect.left >= width ? rect.left - width : innerWidth - width
  child.style.left = Math.max(0,left) + 'px'
  child.style.top = Math.max(0,Math.min(button.getBoundingClientRect().top - 5,innerHeight - height)) + 'px'
  if (focus) child.querySelector<HTMLButtonElement>('button:enabled')?.focus()
}
function close() { menu.value = undefined }
function outside(event: Event) {
  if (event.type === 'scroll' && expanded.value) return
  if (!(event.target instanceof Node) || !panel.value?.contains(event.target)) close()
}
function activate() {
  const item = menu.value
  close()
  if (item?.source.isConnected || item?.groups) item.run()
}
function send(wall: number) {
  const login = menu.value?.login
  const target = walls.value.find(candidate => candidate.number === wall)
  if (login && target && !target.patrol && !target.full && !target.channels.includes(login)) {
    window.casterSendWall?.(wall, login)
  }
}
function key(event: KeyboardEvent) {
  if (!menu.value || !panel.value) return
  const child = submenu.value
  const inside = child?.contains(document.activeElement)
  if (event.key === 'Escape' || (event.key === 'ArrowLeft' && child)) {
    if (child && event.key === 'ArrowLeft') {
      const trigger = currentTrigger()
      expanded.value = undefined
      trigger?.focus({preventScroll:true})
    } else {
      menu.value.source.closest('button')?.focus({preventScroll:true})
      close()
    }
  } else if (event.key === 'ArrowRight' && wallSubmenu.value && document.activeElement === wallTrigger.value) {
    expand('walls', true)
  } else if (event.key === 'ArrowRight' && document.activeElement === groupTrigger.value) {
    expand('groups', true)
  } else if (['ArrowUp','ArrowDown','Home','End'].includes(event.key)) {
    const list = inside && child ? child : panel.value
    const buttons = Array.from(list.querySelectorAll<HTMLButtonElement>(':scope > button:enabled'))
    const current = buttons.findIndex(button => button === document.activeElement)
    const next = event.key === 'Home' ? 0 : event.key === 'End' ? buttons.length - 1 : current + (event.key === 'ArrowDown' ? 1 : -1)
    if (!inside) expanded.value = undefined
    buttons[(next + buttons.length) % buttons.length]?.focus()
  } else return
  event.stopPropagation()
  event.preventDefault()
}
function about() {
  if (location.search === '?settings') window.dispatchEvent(new Event('cw-about'))
  else if (window.casterLiveChat) window.casterLiveChat({action:'about'})
  else window.open('/?settings#about','cw-settings','popup,width=760,height=560')
}
function general(event: MouseEvent) {
  if (event.defaultPrevented || !(event.target instanceof Element)) return
  if (event.target.closest('input,textarea,select,[contenteditable],dialog,.tile-menu,a')) return
  offer(event,'About',about)
}
watch(() => JSON.stringify(walls.value.map(wall => [wall.number, wallName(wall.number)])), async () => {
  if (expanded.value !== 'walls') return
  const focused = document.activeElement
  const focusWasInside = submenu.value?.contains(focused)
  if (!wallSubmenu.value) {
    expanded.value = undefined
    if (focusWasInside) wallTrigger.value?.focus({preventScroll:true})
    return
  }
  await nextTick()
  if (expanded.value === 'walls') void expand('walls', !!focusWasInside && !focused?.isConnected)
})
watch(menu, () => { expanded.value = undefined })
watch(menu, item => {
  const el = panel.value
  if (!item || !el) return
  if (el.showPopover && !el.matches(':popover-open')) el.showPopover()
  el.style.left = Math.max(0,Math.min(item.x,innerWidth-el.offsetWidth-(item.groups ? Math.min(150,innerWidth-el.offsetWidth) : 0))) + 'px'
  el.style.top = Math.max(0,Math.min(item.y,innerHeight-el.offsetHeight)) + 'px'
  el.querySelector('button')?.focus({preventScroll:true})
},{flush:'post'})
const dismiss = ['blur','resize','cw-chat-logout']
onMounted(() => {
  document.addEventListener('contextmenu',general)
  document.addEventListener('pointerdown',outside,true)
  document.addEventListener('focusin',outside)
  window.addEventListener('scroll',outside,true)
  window.addEventListener('keydown',key,true)
  for (const event of dismiss) window.addEventListener(event,close)
})
onBeforeUnmount(() => {
  document.removeEventListener('contextmenu',general)
  document.removeEventListener('pointerdown',outside,true)
  document.removeEventListener('focusin',outside)
  window.removeEventListener('scroll',outside,true)
  window.removeEventListener('keydown',key,true)
  for (const event of dismiss) window.removeEventListener(event,close)
  close()
})
</script>

<template>
  <div v-if="menu" ref="panel" popover="manual" class="tile-menu context-actions" role="menu">
    <button ref="wallTrigger" type="button" role="menuitem" :aria-haspopup="wallSubmenu ? 'menu' : undefined"
      :aria-expanded="wallSubmenu ? expanded === 'walls' : undefined" @pointerenter="expand('walls')" @click="wallSubmenu ? expand('walls', true) : activate()">
      <component :is="icons[menu.label]" :size="16" aria-hidden="true"/>{{ t(menu.label) }}<ChevronRight v-if="wallSubmenu" :size="15" aria-hidden="true"/>
    </button>
    <button v-if="menu.groups" ref="groupTrigger" role="menuitem" aria-haspopup="menu" :aria-expanded="expanded === 'groups'" @pointerenter="expand('groups')" @click="expand('groups', true)">
      <Users :size="16" aria-hidden="true"/>{{ t('Add to group') }}<ChevronRight :size="15" aria-hidden="true"/>
    </button>
    <div v-if="expanded === 'walls' && wallSubmenu && menu.login" ref="submenu" class="tile-menu group-choices" role="menu" :aria-label="t('Add stream')">
      <button v-for="wall in walls" :key="wall.number" type="button" role="menuitemcheckbox" class="send-wall"
        :aria-checked="wall.channels.includes(menu.login)" :aria-disabled="wall.patrol || wall.full || wall.channels.includes(menu.login)"
        :title="wall.patrol ? t('Patrol running') : wall.full ? t('All 64 slots are in use.') : undefined"
        @click="send(wall.number)">
        <Check :class="{unchecked:!wall.channels.includes(menu.login)}" :animated="false" :size="16" aria-hidden="true"/><span>{{ wallName(wall.number) }}</span>
      </button>
    </div>
    <div v-else-if="expanded === 'groups' && menu.groups" ref="submenu" class="tile-menu group-choices" role="menu" :aria-label="t('Add to group')">
      <span v-if="!menu.groups.length">{{ t('No groups yet') }}</span>
      <button v-for="choice in menu.groups" :key="choice.id" role="menuitemcheckbox" :aria-checked="choice.joined" @click="choice.toggle()">
        <Check :class="{unchecked:!choice.joined}" :size="16" aria-hidden="true"/><span>{{ choice.name }}</span>
      </button>
    </div>
  </div>
</template>

<style scoped>
.context-actions { overflow:visible; }
.context-actions > button[aria-expanded=true] { background:var(--control-hover); color:var(--accent); }
.group-choices { max-height:min(60vh,420px); width:min(216px,100vw); overscroll-behavior:contain; }
.group-choices > span { display:block; padding:8px; color:var(--muted); }
.group-choices button { overflow-wrap:anywhere; }
.send-wall[aria-disabled=true]:not([aria-checked=true]) { opacity: .6; cursor: default; }
.send-wall[aria-disabled=true]:not([aria-checked=true]):is(:hover, :focus-visible) { background: transparent; color: inherit; }
.unchecked { visibility:hidden; }
</style>
