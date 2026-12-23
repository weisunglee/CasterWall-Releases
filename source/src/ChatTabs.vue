<script setup lang="ts">
import { locale, t } from './i18n'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { ChevronDown } from 'pulsoicon-vue/icons/chevron-down'
import { ChevronUp } from 'pulsoicon-vue/icons/chevron-up'
import SharedChatRoster from './SharedChatRoster.vue'
import type { Roster } from './sharedChat'
import { useTabOrder } from './useTabOrder'

const props = defineProps<{ tabs: string[]; rosters: Map<string, Roster>; unavailable: boolean; title: (login: string) => string; avatar: (login: string) => string | undefined }>()
const selected = defineModel<string>({ required: true })
const emit = defineEmits<{ reorder: [tabs: string[]]; choose: [login: string]; add: [login: string] }>()
const { order, dragging, start, guardClick, resetClick } = useTabOrder(() => props.tabs, tabs => emit('reorder', tabs))
const nav = ref<HTMLElement>()
const more = ref<HTMLButtonElement>()
const expanded = ref(false)
const overflow = ref(false)
const left = ref(false)
const right = ref(false)
const hint = ref('')
const toggleLabel = computed(() => expanded.value ? t('Collapse chat tabs') : t('Expand chat tabs'))

const host = ref('')
const roster = computed(() => props.rosters.get(host.value))
const anchor = ref(6)
function separators(login: string) {
  const names = props.rosters.get(login)?.partners.map(p => p.name) ?? []
  if (locale.value === 'zh-TW') return names.slice(1).map(() => t(' and '))
  return new Intl.ListFormat(locale.value).formatToParts(names).filter(part => part.type === 'literal').map(part => part.value)
}
function sharingLabel(login: string) {
  const joiners = separators(login)
  const names = props.rosters.get(login)?.partners.map((p,i) => (joiners[i-1] ?? '') + p.name)
  return t('{a} is sharing chat with {b}', { a: primary(login), b: names?.join('') })
}
function primary(login: string) {
  return props.title(login).replace('（' + login + '）', '')
}
let closing: number | undefined
let pinned = false
function dismiss() {
  clearTimeout(closing)
  pinned = false
  host.value = ''
}
function show(login: string, event: Event, click = false) {
  if (dragging.value) return
  clearTimeout(closing)
  if (click && pinned && login === host.value) return dismiss()
  if (!click && pinned) return
  pinned = click
  hint.value = ''
  host.value = login
  positionRoster(event.currentTarget as HTMLElement)
  if (click) nextTick(() => nav.value?.querySelector<HTMLButtonElement>('.shared-roster .identity')?.focus({preventScroll:true}))
}
function positionRoster(trigger = nav.value?.querySelector<HTMLElement>('.shared-trigger[aria-expanded=true]')) {
  if (!trigger || !nav.value) return
  const rect = trigger.parentElement!.getBoundingClientRect()
  const bounds = nav.value.getBoundingClientRect()
  anchor.value = Math.max(6, Math.min(rect.left - bounds.left, bounds.width - 220))
}
function keepOpen() { clearTimeout(closing) }
function leave() {
  clearTimeout(closing)
  if (!pinned) closing = window.setTimeout(dismiss, 200)
}
watch([roster,dragging], () => { if (!roster.value || dragging.value) dismiss() })

function row() {
  return nav.value!.querySelector<HTMLElement>('.tab-row')!
}
function edges() {
  if (host.value) positionRoster()
  const strip = row()
  left.value = !expanded.value && strip.scrollLeft > 1
  right.value = !expanded.value && strip.scrollWidth - strip.clientWidth - strip.scrollLeft > 1
}
function wheel(event: WheelEvent) {
  if (!overflow.value || expanded.value || event.ctrlKey || event.metaKey || Math.abs(event.deltaX) >= Math.abs(event.deltaY)) return
  const strip = row()
  const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? strip.clientWidth : 1
  event.preventDefault()
  strip.scrollLeft += event.deltaY * unit
}
function revealSelection(focus = false) {
  if (!nav.value) return
  const strip = row()
  const button = strip.querySelector<HTMLButtonElement>('[aria-pressed=true]')
  if (!button) return
  if (focus) button.focus({preventScroll:true})
  strip.scrollTop = expanded.value ? button.offsetTop - (strip.clientHeight - button.offsetHeight) / 2 : 0
  strip.scrollLeft = expanded.value ? 0 : button.offsetLeft - (strip.clientWidth - button.offsetWidth) / 2
  edges()
}
function measure() {
  const strip = row()
  const button = strip.firstElementChild as HTMLElement | null
  if (!button) return
  const gap = parseFloat(getComputedStyle(strip).columnGap)
  const width = nav.value!.clientWidth - strip.offsetLeft * 2
  overflow.value = props.tabs.length * (button.offsetWidth + gap) - gap > width
  const restoreFocus = !overflow.value && document.activeElement === more.value
  if (!overflow.value && expanded.value) close()
  nextTick(() => revealSelection(restoreFocus))
}
function label(login: string) {
  const name = props.title(login)
  return name.toLowerCase() === login ? `${name}（${login}）` : name
}
function close() {
  dismiss()
  expanded.value = false
  hint.value = ''
}
function toggle() {
  dismiss()
  more.value?.focus()
  expanded.value = !expanded.value
}
function escape(event: KeyboardEvent) {
  if (host.value) {
    event.stopPropagation()
    nav.value?.querySelector<HTMLButtonElement>('.shared-trigger[aria-expanded=true]')?.focus()
    dismiss()
    return
  }
  if (!expanded.value) return
  event.stopPropagation()
  close()
  more.value?.focus()
}
function outside(event: Event) {
  if (event.type === 'focusin' && !(event.target as Element).matches(':focus-visible')) return
  if (!nav.value?.contains(event.target as Node)) close()
}
function choose(login: string) {
  selected.value = login
  emit('choose', login)
  close()
  nextTick(() => revealSelection(true))
}
watch(selected, close)
watch([selected, expanded], () => revealSelection(), { flush: 'post' })
watch(() => props.tabs.length, measure, { flush: 'post' })
let observer: ResizeObserver
onMounted(() => {
  observer = new ResizeObserver(measure)
  observer.observe(nav.value!)
  document.addEventListener('click', outside)
  document.addEventListener('focusin', outside)
})
onBeforeUnmount(() => {
  clearTimeout(closing)
  observer.disconnect()
  document.removeEventListener('click', outside)
  document.removeEventListener('focusin', outside)
})
</script>

<template>
  <nav ref="nav" class="chat-tabs" :class="{ sorting: dragging }" :aria-label="t('Chat tabs')" @keydown.esc="escape" @pointerdown.capture="resetClick" @click.capture="guardClick">
    <TransitionGroup tag="div" class="tab-row" :class="{ 'chat-grid': expanded, left, right }" name="tab" @scroll="edges" @wheel="wheel">
      <div v-for="login in order" :key="login" class="tab-pair" :class="{ dragging: dragging === login }" :style="{ '--session-color': rosters.get(login)?.color }">
        <button class="avatar" :class="{ dragging: dragging === login }" @pointerdown="start($event, login)" @mousedown.prevent @dragstart.prevent type="button" :aria-label="label(login)" :aria-pressed="selected === login"
          @mouseenter="hint = label(login)" @mouseleave="hint = ''" @focus="hint = label(login)" @blur="hint = ''" @click="choose(login)">
          {{ title(login).slice(0, 1) }}
          <img v-if="avatar(login)" :key="avatar(login)" :src="avatar(login)" alt="" referrerpolicy="no-referrer" @error="($event.target as HTMLImageElement).hidden = true">
        </button>
        <button v-if="rosters.has(login)" class="shared-trigger" type="button" :aria-label="sharingLabel(login)"
          :aria-expanded="host === login" :aria-controls="host === login ? 'shared-roster' : undefined"
          @mouseenter="show(login, $event)" @mouseleave="leave" @click="show(login, $event, true)">
          <span aria-hidden="true"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="9" cy="12" r="5.5"/><circle cx="15" cy="12" r="5.5"/></svg></span>
        </button>
      </div>
    </TransitionGroup>
    <button v-if="overflow" ref="more" class="more-tabs" type="button" :aria-label="toggleLabel" :title="toggleLabel" :aria-expanded="expanded" @click="toggle">
      <component :is="expanded ? ChevronUp : ChevronDown" :size="17" aria-hidden="true"/>
    </button>
    <SharedChatRoster v-if="roster" :name="primary(host)" :avatar="avatar(host)" :roster="roster" :style="{ left: anchor + 'px' }"
      :label="sharingLabel(host)" :separators="separators(host)" :unavailable="unavailable" @mouseenter="keepOpen" @mouseleave="leave" @add="emit('add', $event)"/>
    <span v-if="hint && !dragging && !host" class="tab-hint" aria-hidden="true">{{ hint }}</span>
  </nav>
</template>

<style scoped>
.chat-tabs { position: relative; flex: none; display: flex; align-items: flex-start; gap: 6px; padding: 6px; }
.tab-row { flex: 1; min-width: 0; display: flex; position: relative; gap: 4px; overflow: auto hidden; scrollbar-width: none; overflow-anchor: none; overscroll-behavior: contain; }
.tab-row::-webkit-scrollbar { display: none; }
.tab-row.left { --start: transparent; }
.tab-row.right { --end: transparent; }
.tab-row.left, .tab-row.right { mask-image: linear-gradient(90deg, var(--start, black), black 16px, black calc(100% - 16px), var(--end, black)); }
.chat-grid { flex-wrap: wrap; max-height: min(188px, 40vh); overflow: hidden auto; }
.tab-pair { display:grid; flex:none; width:44px; height:44px }
.tab-pair > * { grid-area:1/1 }
.shared-trigger { position:relative; z-index:1; place-self:end; display:grid; place-items:end center; width:25px; height:25px; padding:0; background:transparent; border:0; margin:0 -3px -3px 0 }
.shared-trigger span { display:grid; place-items:center; width:18px; height:17px; border-radius:10px; background:var(--selected-surface); border:1px solid var(--session-color); color:var(--session-color) }
.shared-trigger:is(:hover,[aria-expanded=true]) span { background:var(--accent); color:var(--accent-text) }
.shared-trigger svg { width:12px; height:12px }
.tab-row:has(.shared-trigger) { padding:0 3px 3px 0; margin:0 -3px -3px 0 }
.avatar { padding: 0; border: 0; width: 44px; height: 44px; }
.avatar { touch-action: none; user-select: none; cursor: grab; }
.avatar img { inset: 3px; width: 38px; height: 38px; border-radius: 50%; }
.avatar:hover { background: var(--chat-tab-hover); }
.avatar[aria-pressed=true] { outline: 2px solid var(--tile-focus); outline-offset: -2px; }
.avatar:focus-visible::after { content: ''; position: absolute; inset: 3px; border: 2px solid var(--keyboard-focus); border-radius: 50%; }
.more-tabs {
  display: grid;
  place-items: center;
  flex: none;
  width: 30px;
  height: 30px;
  margin-block-start: 7px;
  padding: 0;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface);
  color: var(--muted);
}
.more-tabs svg { pointer-events: none; }
.more-tabs[aria-expanded=true], .more-tabs:hover { color: var(--accent); border-color: var(--accent); }
.more-tabs:hover { background: color-mix(in srgb, var(--accent) 26%, var(--surface)); }
.more-tabs:focus-visible { outline: 2px solid var(--tile-focus); outline-offset: 2px; }
.sorting, .sorting .avatar { cursor: grabbing; }
.avatar.dragging { z-index: 1; opacity: .85; box-shadow: 0 0 0 2px var(--muted); }
@media (prefers-reduced-motion: no-preference) {
  .tab-move { transition: var(--reorder-motion); }
  .tab-move.dragging { transition-duration: 1ms; }
}
.tab-hint { position: absolute; z-index: 3; top: 100%; left: 0; right: 0; border: 1px solid var(--border); background: var(--surface); border-radius: 8px; pointer-events: none; padding: 6px; font-size: 13px; overflow-wrap: anywhere; }
</style>
