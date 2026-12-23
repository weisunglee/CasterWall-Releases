<script setup lang="ts">
import { nextTick, ref, watch } from 'vue'
import { Check } from 'pulsoicon-vue/icons/check'
import { ChevronDown } from 'pulsoicon-vue/icons/chevron-down'
import { msg, t } from './i18n'
import { playerAvailable, playerPreferences, savePlayerPreferences } from './player'

const labels = { auto:msg('Follow automatically'), ask:msg('Ask before following'), off:msg('Do not follow') }
const modes = ['auto','ask','off'] as const
const trigger = ref<HTMLButtonElement>()
const list = ref<HTMLElement>()
const expanded = ref(false)
const cursor = ref(0)

function close() { expanded.value = false }
function toggle(event: MouseEvent) {
  if (!expanded.value) open()
  else if (event.detail === 0) choose(modes[cursor.value])
  else close()
}
function choose(mode: typeof modes[number]) {
  close()
  if (mode === playerPreferences.value.raid) return
  playerPreferences.value.raid = mode
  savePlayerPreferences()
}
async function open() {
  trigger.value?.focus({preventScroll:true})
  cursor.value = modes.indexOf(playerPreferences.value.raid)
  expanded.value = true
  await nextTick()
  const panel = list.value
  const rect = trigger.value?.getBoundingClientRect()
  if (!panel || !rect) return
  const below = innerHeight - rect.bottom - 4
  const above = rect.top - 4
  const flip = panel.offsetHeight > below && above > below
  panel.style.maxHeight = Math.max(0,flip ? above : below) + 'px'
  panel.style.top = (flip ? above - panel.offsetHeight : rect.bottom + 4) + 'px'
  panel.style.left = Math.max(0, Math.min(rect.right - panel.offsetWidth, innerWidth - panel.offsetWidth)) + 'px'
  reveal()
}
function reveal() {
  list.value?.children[cursor.value]?.scrollIntoView({block:'nearest'})
}
function move(step: number) {
  if (!expanded.value) return open()
  cursor.value = (cursor.value + step + modes.length) % modes.length
  reveal()
}
function outside(event: Event) {
  if (event.target instanceof Node && (list.value?.contains(event.target) || trigger.value?.contains(event.target))) return
  close()
}
watch(expanded, (visible, _, cleanup) => {
  if (!visible) return
  const controller = new AbortController()
  const options = {capture:true,signal:controller.signal}
  window.addEventListener('pointerdown',outside,options)
  window.addEventListener('scroll',outside,options)
  window.addEventListener('resize',close,options)
  window.addEventListener('blur',close,{signal:controller.signal})
  cleanup(() => controller.abort())
})
</script>

<template>
  <button ref="trigger" class="raid-trigger" type="button" role="combobox" :aria-label="t('Raids')"
    :disabled="!playerAvailable" :aria-expanded="expanded" :aria-controls="expanded ? 'raid-options' : undefined"
    :aria-activedescendant="expanded ? 'raid-' + modes[cursor] : undefined"
    @click="toggle" @blur="close"
    @keydown.down.prevent="move(1)" @keydown.up.prevent="move(-1)" @keydown.esc.prevent="close" @keydown.tab="close">
    {{ t(labels[playerPreferences.raid]) }}<ChevronDown :size="14" aria-hidden="true"/>
  </button>
  <div v-if="expanded" id="raid-options" ref="list" role="listbox" :aria-label="t('Raids')" class="tile-menu raid-options" @mousedown.prevent>
    <div v-for="(mode,index) in modes" :id="'raid-' + mode" :key="mode" role="option"
      :aria-selected="playerPreferences.raid === mode" :class="{highlight:index === cursor}"
      @mousemove="cursor = index" @click="choose(mode)">
      {{ t(labels[mode]) }}<Check v-if="playerPreferences.raid === mode" :size="15" aria-hidden="true"/>
    </div>
  </div>
</template>

<style scoped>
.preferences .options .raid-trigger { display:flex; align-items:center; gap:6px; max-width:60%; color:inherit; }
.raid-options [role=option] { display:flex; align-items:center; justify-content:space-between; gap:12px; padding:5px 8px; min-height:34px; border-radius:5px; cursor:pointer; }
.raid-options [aria-selected=true] { color:var(--accent); }
.raid-options .highlight { background:var(--control-hover); }
</style>
