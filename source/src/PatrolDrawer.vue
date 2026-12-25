<script setup lang="ts">
import { useSaved } from './useSaved'
import { Check } from 'pulsoicon-vue/icons/check'
import EditAction from './EditAction.vue'
import { t } from './i18n'
import { nextTick, ref, shallowReactive } from 'vue'
import { GalleryHorizontalEnd } from 'pulsoicon-vue/icons/gallery-horizontal-end'
import { RefreshCw } from 'pulsoicon-vue/icons/refresh-cw'
import { Play } from 'pulsoicon-vue/icons/play'
import { Pencil } from 'pulsoicon-vue/icons/pencil'
import { FolderOpen } from 'pulsoicon-vue/icons/folder-open'
import { Trash } from 'pulsoicon-vue/icons/trash'
import { GripVertical } from 'pulsoicon-vue/icons/grip-vertical'
import { columns, layouts, parseChannel, type Group } from './wall'

const { saved, showSaved } = useSaved()
const props = defineProps<{snapshot:(name:string)=>Group; avatar:(login:string)=>string|undefined; available:boolean}>()
const groups = defineModel<Group[]>('groups',{required:true})
const seconds = defineModel<number>('seconds',{required:true})
const emit = defineEmits<{closed:[]; start:[]; load:[group:Group]}>()
const dialog = ref<HTMLDialogElement>()
const input = ref<HTMLInputElement>()
const draft = ref('')
const action = ref<'save'|'rename'|'delete'|'update'>()
const selected = ref(-1)
const dragging = ref(-1)
const over = ref(-1)

function channelCount(group: Group) {
  const count = new Set(group.urls.filter(Boolean)).size
  return count === 1 ? t('1 channel') : t('{a} channels', { a: count })
}

function reset() {
  action.value = undefined
  selected.value = dragging.value = over.value = -1
}
const previews = shallowReactive(new Map<string,HTMLCanvasElement>())
function capture() {
  const urls = props.snapshot('').urls
  const keep = new Set([...urls,...groups.value.flatMap(group => group.urls)])
  for (const url of previews.keys()) if (!keep.has(url)) previews.delete(url)
  for (const video of Array.from(document.querySelectorAll<HTMLVideoElement>('.tile[data-slot] video'))) {
    const slot = Number(video.closest<HTMLElement>('[data-slot]')?.dataset.slot)
    if (video.readyState < 2 || !urls[slot-1]) continue
    const canvas = document.createElement('canvas')
    canvas.width = 96
    canvas.height = 54
    canvas.getContext('2d')?.drawImage(video,0,0,96,54)
    previews.set(urls[slot-1],canvas)
  }
}
function draw(element:unknown,url:string) {
  const preview = previews.get(url)
  if (element instanceof HTMLCanvasElement && preview) element.getContext('2d')?.drawImage(preview,0,0)
}
function open() {
  capture()
  reset()
  dialog.value?.showModal()
}
defineExpose({open})
function edit(mode:typeof action.value,i = -1) {
  selected.value = i
  action.value = mode
  draft.value = groups.value[i]?.name ?? ''
  nextTick(() => input.value?.select())
}
function confirm() {
  const i = selected.value
  const name = draft.value.trim()
  if (!name) return
  if (action.value === 'save') {
    groups.value.push(props.snapshot(name))
    nextTick(() => dialog.value?.querySelector<HTMLButtonElement>('.row:last-child .load')?.focus())
  } else if (action.value === 'rename') groups.value[i].name = name
  else if (action.value === 'delete') groups.value.splice(i,1)
  else if (action.value === 'update') {
    const preset = props.snapshot(name)
    const previous = groups.value[i].audioSlot
    if (previous && previous <= preset.layout) preset.audioSlot ??= previous
    groups.value[i] = preset
  }
  if (action.value !== 'delete') showSaved(String(i < 0 ? groups.value.length - 1 : i))
  reset()
}
function reorder(from:number,to:number) {
  if (to >= 0 && to < groups.value.length && from !== to) {
    groups.value.splice(to,0,...groups.value.splice(from,1))
    nextTick(() => dialog.value?.querySelectorAll<HTMLButtonElement>('.handle')[to]?.focus())
  }
  reset()
}
function grab(event:PointerEvent,i:number) {
  if (event.button || !event.isPrimary) return
  reset()
  dragging.value = over.value = i
  ;(event.currentTarget as HTMLElement).setPointerCapture(event.pointerId)
}
function move(event:PointerEvent) {
  if (dragging.value < 0) return
  const list = dialog.value!.querySelector('.groups')!
  const rect = list.getBoundingClientRect()
  if (event.clientY < rect.top+24) list.scrollTop -= 12
  if (event.clientY > rect.bottom-24) list.scrollTop += 12
  const row = document.elementFromPoint(event.clientX,event.clientY)?.closest<HTMLElement>('[data-group]')
  if (row) over.value = Number(row.dataset.group)
}
function duration(value:number) {
  seconds.value = Number.isFinite(value) ? Math.max(5, Math.min(3600, Math.round(value))) : 30
}
function change(event:Event) {
  const field = event.target as HTMLInputElement
  duration(field.valueAsNumber)
  field.value = String(seconds.value)
}
</script>

<template>
  <dialog ref="dialog" @close="emit('closed')" :aria-label="t('Patrol settings')" @click.self="dialog?.close()">
    <div class="drawer">
      <div class="heading">
        <GalleryHorizontalEnd :size="25" aria-hidden="true"/><h2>{{ t('Patrol settings') }}</h2>
        <button :aria-label="t('Close patrol settings')" autofocus @click="dialog?.close()"><svg width="20" height="20" viewBox="0 0 20 20" aria-hidden="true"><path d="M3 3L17 17M17 3L3 17" stroke="currentColor" stroke-width="1.6"/></svg></button>
      </div>
      <div class="tools">
        <strong>{{ t('Presets') }}</strong>
        <button class="save" :disabled="groups.length >= 64" @click="edit('save')"><span aria-hidden="true">＋</span>{{ t('Save preset') }}</button>
      </div>
      <form v-if="action" @submit.prevent="confirm">
        <input v-if="action === 'save' || action === 'rename'" ref="input" v-model="draft" required maxlength="60" :placeholder="t('Preset name')" :aria-label="t('Preset name')">
        <span v-else>{{ action === 'delete' ? t('Delete') : t('Update with the current layout') }}「{{ draft }}」？</span>
        <EditAction @click="reset"/>
        <EditAction save :label="action === 'delete' ? t('Delete') : action === 'update' ? t('Update') : undefined" :disabled="!draft.trim()"/>
      </form>
      <div class="groups">
        <p v-if="!groups.length">{{ t('Save the current layout to create your first preset.') }}</p>
        <div v-for="(group,i) in groups" :key="i" :data-group="i" class="row" :class="{over:over === i}">
          <button class="handle" :aria-label="t('Reorder {a}', { a: group.name })" @pointerdown="grab($event,i)" @pointermove="move"
            @pointerup="dragging >= 0 && reorder(dragging,over)" @pointercancel="reset" @lostpointercapture="dragging >= 0 && reset()"
            @keydown.up.prevent="reorder(i,i-1)" @keydown.down.prevent="reorder(i,i+1)"><GripVertical :size="18"/></button>
          <button class="load" :aria-describedby="'patrol-summary-' + i" :aria-label="t('Load {a} from thumbnail', { a: group.name })" :title="t('Load {a}', { a: group.name })" @click="dialog?.close(); emit('load',group)">
            {{ String(i+1).padStart(2,'0') }}
            <span class="preview" :class="'layout-'+group.layout" :style="{'--cols':columns[layouts.indexOf(group.layout)]}">
              <span v-for="(url,j) in group.urls" :key="j" :data-cell="j+1" :class="{occupied:url}">
                <canvas v-if="previews.has(url)" :ref="element => draw(element,url)" width="96" height="54"/>
                <img v-else-if="url && avatar(parseChannel(url))" :src="avatar(parseChannel(url))" alt="">
                <template v-else>{{ parseChannel(url).slice(0,1).toUpperCase() }}</template>
              </span>
            </span>
            <span class="label">
              <strong><Check v-if="saved === String(i)" :size="14" :aria-label="t('Saved')"/>{{ group.name }}</strong>
              <small :id="'patrol-summary-' + i"><span>{{ group.layout === 1 ? t('1 slot') : t('{a} slots', { a: group.layout }) }}</span> · <span>{{ channelCount(group) }}</span></small>
            </span>
          </button>
          <div class="actions">
            <button :aria-label="t('Rename {a}', { a: group.name })" :title="t('Rename')" @click="edit('rename',i)"><Pencil :size="17"/></button>
            <button :aria-label="t('Load {a}', { a: group.name })" :title="t('Load')" @click="dialog?.close(); emit('load',group)"><FolderOpen :size="17"/></button>
            <button :aria-label="t('Update {a}', { a: group.name })" :title="t('Update with the current layout')" @click="edit('update',i)"><RefreshCw :size="17"/></button>
            <button :aria-label="t('Delete {a}', { a: group.name })" :title="t('Delete')" @click="edit('delete',i)"><Trash :size="17"/></button>
          </div>
        </div>
      </div>
      <div class="duration">
        <strong>{{ t('Duration') }}</strong>
        <button :aria-label="t('Less time')" :disabled="seconds <= 5" @click="duration(seconds-5)">−</button>
        <input type="number" :aria-label="t('Duration in seconds')" min="5" max="3600" :value="seconds" @change="change">{{ t('s') }}
        <button :aria-label="t('More time')" :disabled="seconds >= 3600" @click="duration(seconds+5)">＋</button>
      </div>
      <p v-if="!available">{{ t('Start patrol from the desktop app.') }}</p>
      <button class="start" :disabled="!available || !groups.length || !!action" @click="dialog?.close(); emit('start')"><Play :size="22"/>{{ t('Start patrol') }}</button>
    </div>
  </dialog>
</template>

<style scoped>
dialog { inset:0; margin:0 0 0 auto; width:min(410px,100%); height:100%; max-width:none; max-height:none; border:0; padding:0; background:var(--sidebar); color:inherit; box-shadow:-8px 0 28px var(--shadow-strong) }
dialog::backdrop { background:var(--backdrop-subtle) }
@media (prefers-reduced-motion:no-preference) {
  dialog[open] { animation:enter .19s ease-out }
  @keyframes enter { from { transform:translateX(100%) } }
}
.drawer { height:100%; display:flex; flex-direction:column; gap:12px; padding:0 16px 18px; overflow:auto }
.heading,.tools,.duration,.row,button,form,.actions { display:flex; align-items:center }
.heading,.duration { gap:10px; padding:14px 0; border-bottom:1px solid var(--border) }
.heading>svg,.save span { color:var(--accent) }
h2 { margin:0; font-size:21px; flex:1 }
button { justify-content:center; background:transparent; border:1px solid transparent; padding:5px; white-space:nowrap }
button:enabled:hover { background:var(--patrol-control-hover); color:var(--accent) }
button:disabled { opacity:.45; cursor:default }
.tools { justify-content:space-between }
.save { border-color:var(--accent); font-size:14px; padding:5px 10px; gap:6px }
form span { min-width:0 }
form { gap:6px; font-size:14px; overflow-wrap:anywhere }
form input { flex:1; min-width:0 }
.groups { flex:1; min-height:64px; overflow:auto; overscroll-behavior:contain }
p { color:var(--muted); text-align:center; font-size:14px }
.row { flex-wrap:wrap; background:var(--surface); border:1px solid var(--border); border-radius:8px; margin-bottom:7px; padding:2px 4px 2px 0 }
.over { border-color:var(--accent) }
.handle { touch-action:none; cursor:grab; color:var(--muted); height:54px }
.load { flex:1; min-width:0; gap:6px; text-align:left; padding-inline:0; font-variant-numeric:tabular-nums }
.label { flex:1; min-width:0 }
.label strong { display:block; overflow:hidden; text-overflow:ellipsis }
small { display:block; margin-top:3px; color:var(--muted); white-space:normal }
small span { white-space:nowrap }
.preview { display:grid; width:clamp(48px,17vw,72px); aspect-ratio:16/9; gap:1px; grid-template-columns:repeat(var(--cols),minmax(0,1fr)); grid-auto-rows:minmax(0,1fr); background:black; border-radius:4px; overflow:hidden }
.preview span { display:grid; place-items:center; overflow:hidden; font-size:11px; color:var(--accent); background:var(--background) }
.preview .occupied { background:var(--patrol-preview-occupied) }
.preview img,.preview canvas { width:100%; height:100%; min-height:0; object-fit:cover }
.layout-3 span:first-child { grid-row:span 2 }
:is(.layout-6,.layout-8) span:first-child { grid-area:span 2/span 2 }
.layout-8 span:last-child { grid-column:span 2 }
.actions { margin-left:auto }
.actions button { width:30px; height:32px }
.actions button:last-child:hover,.actions button:last-child:focus-visible { color:var(--destructive-hover) }
.duration { border-top:1px solid var(--border); border-bottom:none; padding-bottom:0; gap:0 }
.duration strong { flex:1 }
.duration button { border-color:var(--border); width:36px; font-size:18px }
.duration input { width:60px; text-align:center; padding-inline:0; background:transparent; border:0; appearance:textfield }
.duration input::-webkit-inner-spin-button { appearance:none }
.duration button:last-child { margin-left:10px }
.start,.start:enabled:hover { background:var(--accent); color:var(--patrol-start-text); font-weight:bold; font-size:19px; gap:10px; padding:11px }
@media(max-width:395px) {
  .actions { width:100%; justify-content:flex-end }
  .actions button { width:38px }
}
@media(max-width:355px) {
  .drawer { padding-inline:8px; font-size:14px }
  .load { gap:4px }
  .row button:not(.load) { padding-inline:3px }
}
</style>
