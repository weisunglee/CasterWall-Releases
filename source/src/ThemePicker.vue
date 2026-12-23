<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { Check, Plus, RotateCcw, Pencil, Trash } from 'pulsoicon-vue'
import { t } from './i18n'
import { closeColorPanel } from './colorPanel'
import EditAction from './EditAction.vue'
import ColorField from './ColorField.vue'
import { playerAvailable } from './player'
import { activeTheme, chatColorKeys, colorKeys, defaultChatAppearance, defaultChatColors, paletteRevision, presetColors, selectedChatSlot, themes, type ChatSlot, type ColorKey, type Slot, type Theme } from './themes'
import { appearance, commitColors, commitTheme, editAppearance, editChatAppearance, selectedSlot } from './appearance'

import { preferences } from './chatPreferences'

const props = defineProps<{ chat:boolean }>()
const labels = {
  message:t('Message color'), nickname:t('Single name color'),
  background:t('Background'), surface:t('Panel'), sidebar:t('Sidebar'), border:t('Border'), text:t('Text'),
  muted:t('Secondary text'), accent:t('Accent'), 'tile-focus':t('Focused slot border'),
  'highlight-border':t('Highlighted messages'), 'mention-accent':t('Messages that mention you')
}
const systemBase = computed(() => presetColors(activeTheme.value))
const chatBase = computed(() => {
  void paletteRevision.value
  return defaultChatColors()
})
const chatState = computed(() => appearance.value.chat ?? defaultChatAppearance())
const slots = computed(() => props.chat ? chatState.value.slots : appearance.value.slots)
const selected = computed(() => props.chat ? chatState.value.selected : appearance.value.selected)
const current = computed(() => props.chat ? selectedChatSlot(appearance.value) : selectedSlot.value)
const base = computed(() => ({...systemBase.value,...chatBase.value}))
const palette = computed(() => ({...base.value,...current.value?.colors}))
const name = (index:number) => slots.value[index]?.name || t('Custom {a}',{a:index+1})
const actionLabel = (action:'rename'|'delete') => action === 'rename'
  ? t('Rename {a}',{a:name(selected.value!)})
  : t('Delete {a}',{a:name(selected.value!)})
const swatch = (slot:ChatSlot) => {
  const colors = chatColorKeys.map(key => slot.colors[key])
  return {'--accent':colors[0],'--tile-focus':colors[1],'--surface':colors[2],'--background':colors[3]}
}
const basedOn = (id:Theme) => t('Based on {a}',{a:t(themes.find(item => item.id === id)!.label)})
const dialog = ref<HTMLDialogElement>()
const action = ref<'rename'|'delete'>()
const form = ref<HTMLFormElement>()
const draft = ref('')
let pending:Slot | ChatSlot | undefined
let actionButton:HTMLElement | undefined
async function show(value:NonNullable<typeof action.value>, event:MouseEvent) {
  actionButton = event.currentTarget as HTMLElement
  action.value = value
  draft.value = current.value?.name ?? ''
  await nextTick()
  form.value?.querySelector<HTMLElement>(value === 'rename' ? 'input' : '[type=submit]')?.focus()
}
function fresh():Slot | ChatSlot {
  return props.chat
    ? {colors:{...chatBase.value},name:''}
    : {base:activeTheme.value, colors:{...systemBase.value}, name:''}
}
function selectSlot(index:number, slot:Slot | ChatSlot, field?:ColorKey) {
  if ('base' in slot) {
    editAppearance().slots[index] = slot
    commitTheme(slot.base,index,field)
  } else {
    const chat = editChatAppearance()
    chat.slots[index] = slot
    chat.selected = index
    commitColors(field)
  }
  pending = undefined
  dialog.value?.close()
}
function edit(key:ColorKey, value:string) {
  if (value.toLowerCase() === palette.value[key].toLowerCase() || !/^#[a-f0-9]{6}$/i.test(value)) return
  const index = selected.value ?? slots.value.indexOf(null)
  const next = props.chat
    ? {name:current.value?.name ?? '',colors:{...chatBase.value,...selectedChatSlot(appearance.value)?.colors,[key]:value}}
    : {name:current.value?.name ?? '',base:activeTheme.value,colors:{...systemBase.value,...selectedSlot.value?.colors,[key]:value}}
  if (index < 0) {
    pending = next
    action.value = undefined
    dialog.value?.showModal()
  } else selectSlot(index,next,key)
}
function cancel() {
  pending = undefined
  closeColorPanel()
  dialog.value?.close()
}
function reset() {
  selectSlot(selected.value!, {...fresh(), name:current.value!.name})
}
function selectDefault() {
  editChatAppearance().selected = null
  commitColors()
}
function remove() {
  if (props.chat) {
    editChatAppearance().slots[selected.value!] = null
    selectDefault()
  } else {
    editAppearance().slots[selected.value!] = null
    commitTheme(activeTheme.value,null)
  }
}
function rename() {
  selectSlot(selected.value!, {...current.value!,name:draft.value.replace(/\p{Cc}/gu,'').trim()})
}
async function closeForm() {
  action.value = undefined
  await nextTick()
  if (actionButton?.isConnected) actionButton.focus()
  else document.querySelector<HTMLElement>('.theme-picker input:checked')?.focus()
}
function cancelForm(event:KeyboardEvent) {
  if (event.isComposing || event.keyCode === 229) return
  event.stopPropagation()
  event.preventDefault()
  closeForm()
}
function confirm() {
  if (action.value === 'rename') rename()
  else remove()
  closeForm()
}
watch(selected, () => {
  action.value = undefined
  dialog.value?.close()
})
</script>

<template>
  <template v-if="!chat">
    <h2>{{ t('Color theme') }}</h2>
    <div class="theme-picker" role="radiogroup" :aria-label="t('Color theme')">
      <label v-for="theme in themes" :key="theme.id">
        <input type="radio" name="color-theme" :value="theme.id" :checked="!selectedSlot && activeTheme === theme.id"
          :disabled="!playerAvailable" @change="commitTheme(theme.id,null)">
        <span class="theme-card">
          <span class="theme-swatch" :data-theme-preview="theme.id"></span>
          <span>{{ t(theme.label) }}</span>
          <span v-if="!selectedSlot && activeTheme === theme.id" class="theme-check"><Check :size="12"/></span>
        </span>
      </label>
      <template v-for="(slot,i) in appearance.slots" :key="i">
        <label v-if="slot" :title="name(i)">
          <input type="radio" name="color-theme" :value="'custom-'+i" :checked="appearance.selected === i"
            :disabled="!playerAvailable" @change="selectSlot(i,slot)">
          <span class="theme-card">
            <span class="theme-swatch" :style="{'--accent':slot.colors.accent,'--tile-focus':slot.colors['tile-focus'],'--background':slot.colors.background,'--surface':slot.colors.surface}"></span>
            <span :class="{renamed:slot.name}">{{ name(i) }}</span>
            <span v-if="appearance.selected === i" class="theme-check"><Check :size="12"/></span>
          </span>
        </label>
        <button v-else class="theme-card vacant" :disabled="!playerAvailable" @click="selectSlot(i,fresh())">
          <span class="theme-swatch"><Plus :size="15"/></span>
          <span>{{ name(i) }}</span>
        </button>
      </template>
    </div>
  </template>
  <template v-else>
    <h2>{{ t('Color theme') }}</h2>
    <div class="theme-picker chat-picker" role="radiogroup" :aria-label="t('Color theme')">
      <label>
        <input type="radio" name="chat-theme" :checked="selected === null" :disabled="!playerAvailable" @change="selectDefault">
        <span class="theme-card">
          <span class="theme-swatch" :style="swatch({name:'',colors:chatBase})"></span>
          <span>{{ t('Default') }}</span>
          <span v-if="selected === null" class="theme-check"><Check :size="12"/></span>
        </span>
      </label>
      <template v-for="(slot,i) in chatState.slots" :key="i">
        <label v-if="slot" :title="name(i)">
          <input type="radio" name="chat-theme" :checked="selected === i" :disabled="!playerAvailable" @change="selectSlot(i,slot)">
          <span class="theme-card">
            <span class="theme-swatch" :style="swatch(slot)"></span>
            <span :class="{renamed:slot.name}">{{ name(i) }}</span>
            <span v-if="selected === i" class="theme-check"><Check :size="12"/></span>
          </span>
        </label>
        <button v-else class="theme-card vacant" :disabled="!playerAvailable" @click="selectSlot(i,fresh())">
          <span class="theme-swatch"><Plus :size="15"/></span>
          <span>{{ name(i) }}</span>
        </button>
      </template>
    </div>
  </template>
  <h2 class="color-heading">{{ t('Colors') }}
    <template v-if="current">
      <span>{{ name(selected!) }}<template v-if="!chat"> · {{ basedOn(activeTheme) }}</template></span>
      <button :aria-label="t('Reset colors')" :title="t('Reset colors')" @click="reset"><RotateCcw :size="15"/></button>
      <button :aria-label="actionLabel('rename')" :title="actionLabel('rename')" @click="show('rename',$event)"><Pencil :size="17"/></button>
      <button :aria-label="actionLabel('delete')" :title="actionLabel('delete')" @click="show('delete',$event)"><Trash :size="17"/></button>
    </template>
  </h2>
  <form v-if="action && current" ref="form" class="slot-form" @submit.prevent="confirm" @keydown.esc="cancelForm">
    <input v-if="action === 'rename'" v-model="draft" :aria-label="t('Theme name')" :placeholder="name(selected!)" maxlength="32">
    <span v-else>{{ t('Delete "{a}"?',{a:name(selected!)}) }}</span>
    <EditAction @click="closeForm"/>
    <EditAction save :label="action === 'delete' ? t('Delete') : undefined"/>
  </form>
  <div class="colors" :class="{chat}">
    <ColorField v-for="key in (chat ? chatColorKeys : colorKeys)" :key="key"
      :label="labels[key]" :color-key="key" :model-value="palette[key]" :disabled="!playerAvailable || (key === 'nickname' && preferences.twitch)"
      @update:model-value="edit(key,$event)">
      <small v-if="palette[key] !== base[key]">{{ t('Changed') }}</small>
    </ColorField>
  </div>
  <dialog ref="dialog" @cancel.prevent="cancel" class="theme-dialog" aria-labelledby="theme-title">
    <template v-if="slots.every(Boolean)">
      <strong id="theme-title">{{ t('All custom slots are full') }}</strong>
      <p>{{ t('Which theme should this change replace?') }}</p>
      <button v-for="(slot,i) in slots" :key="i" class="overwrite" @click="selectSlot(i,pending!)">
        {{ name(i) }}<template v-if="slot && 'base' in slot"> · {{ basedOn(slot.base) }}</template> <span>{{ t('Overwrite') }}</span>
      </button>
    </template>
    <button @click="cancel">{{ t('Cancel') }}</button>
  </dialog>
</template>

<style scoped>
.theme-picker { display:grid; grid-template-columns:repeat(9,minmax(0,1fr)); gap:6px; }
.theme-picker label { position:relative; min-width:0; }
.theme-picker input { position:absolute; inset:0; width:100%; height:100%; margin:0; opacity:0; cursor:pointer; }
.theme-picker .theme-card { display:grid; grid-template-columns:minmax(0,1fr); justify-items:center; gap:5px; padding:8px 2px 5px; border:1px solid var(--border); border-radius:8px; background:var(--surface); font-size:11px; pointer-events:none; }
.theme-card span:nth-child(2) { max-width:100%; text-align:center; overflow-wrap:anywhere; }
.theme-card .renamed { white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }
input:checked + .theme-card { border-color:var(--accent); box-shadow:inset 0 0 0 1px var(--accent); }
input:focus-visible + .theme-card { outline:2px solid var(--tile-focus); outline-offset:2px; }
.theme-swatch { width:28px; height:28px; border:1px solid var(--border); border-radius:50%; background:conic-gradient(var(--accent) 25%,var(--tile-focus) 0 50%,var(--surface) 0 75%,var(--background) 0); }
.theme-picker .theme-card.vacant { min-width:0; pointer-events:auto; }
.theme-picker .vacant, .vacant .theme-swatch { color:var(--muted); border-style:dashed; }
.vacant .theme-swatch { display:grid; place-items:center; background:none; }
.theme-check { position:absolute; top:-5px; right:0; display:grid; place-items:center; width:16px; height:16px; border-radius:50%; color:var(--accent-text); background:var(--accent); }
.color-heading, .theme-dialog button, .slot-form { display:flex; align-items:center; gap:7px; }
.color-heading span { color:var(--muted); font-size:12px; font-weight:400; white-space:nowrap; text-overflow:ellipsis; overflow:hidden; }
.color-heading button { display:grid; place-items:center; padding:4px; }
.colors { display:grid; grid-template-columns:repeat(2,minmax(0,1fr)); border:1px solid var(--settings-group-border); background:var(--surface); border-radius:9px; }
.preferences .colors .color-field { display:flex; gap:6px; align-items:center; padding:6px 11px; min-height:40px; border-bottom:1px solid var(--section-divider); font-size:13px; }
.colors .color-field:nth-child(odd) { border-right:1px solid var(--section-divider); }
.colors .color-field:nth-last-child(-n+2) { border-bottom:none; }
.colors small { color:var(--accent-text); background:var(--accent); padding:1px 5px; border-radius:4px; font-size:10px; }
.theme-dialog { color:var(--text); background:var(--surface); border:1px solid var(--border); border-radius:12px; width:min(360px,90vw); overflow-wrap:anywhere; }
.theme-dialog::backdrop { background:var(--backdrop); }
.theme-dialog button { margin-top:9px; }
.theme-dialog .overwrite { width:100%; justify-content:space-between; }
.slot-form { margin:6px 0; }
.slot-form :is(input,span) { flex:1; min-width:0; overflow-wrap:anywhere; }
@media(width > 640px) and (width <= 960px) {
  .theme-picker { grid-template-columns:repeat(6,minmax(0,1fr)); }
  .theme-picker > :nth-child(n+7) { grid-column:span 2; }
  .theme-picker > button.theme-card, .theme-picker > :nth-child(n+7) .theme-card {
    display:flex;
    align-items:center;
    justify-content:center;
    padding:5px 8px;
  }
  .theme-swatch { flex:none; }
}
@media(max-width:640px) { .theme-picker { grid-template-columns:repeat(3,minmax(0,1fr)); } }
@media(max-width:590px) { .colors { display:block; } }
.theme-picker.chat-picker { grid-template-columns:repeat(4,minmax(0,1fr)); }
</style>
