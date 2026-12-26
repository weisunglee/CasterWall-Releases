<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import { Activity } from 'pulsoicon-vue/icons/activity'
import { CircleQuestionMark } from 'pulsoicon-vue/icons/circle-question-mark'
import { Download } from 'pulsoicon-vue/icons/download'
import { RefreshCw } from 'pulsoicon-vue/icons/refresh-cw'
import { Copy } from 'pulsoicon-vue/icons/copy'
import { ExternalLink } from 'pulsoicon-vue/icons/external-link'
import { Folder } from 'pulsoicon-vue/icons/folder'
import { Settings } from 'pulsoicon-vue/icons/settings'
import { Trash } from 'pulsoicon-vue/icons/trash'
import { X } from 'pulsoicon-vue/icons/x'
import PluginFields, { type Column, type Follow, type Rule } from './PluginFields.vue'
import EditAction from './EditAction.vue'
import PluginInfo, { type Description } from './PluginInfo.vue'
import ChoiceSelect from './ChoiceSelect.vue'
import PluginList, { type ListRow } from './PluginList.vue'
import { locale, msg, t } from './i18n'

type State = 'running' | 'failed' | 'outdated' | 'off' | 'restart'
type Setting = { key:string; label:string; hint:string; unit?:string; hiddenRows?:number; columns?:Column[]; type:'channels'|'rules'|'toggle'|'number'|'text'|'password'|'choice'; value:boolean|number|string|string[]|Rule[]; min:number|null; max:number|null; presentation?:'segmented'|null; options:{ value:string; label:string }[] }
type Row = { type:'text'; text:string; tone:'plain'|'muted'|'alert' } | { type:'code'; text:string } | { type:'button'; id:string; label:string; confirm:string } | ListRow
type Line = { at:number; plugin:string; text:string }
type Review = Description & { token:string; replacement?:string; additionalPermissions?:boolean }
type Help = { steps:string[]; links:{index:number; label:string; domain:string}[] }
type Transfer = { progress?:string; downloadError?:string }
type Offer = Transfer & { id:string; name:string; offer:string; summary:string }
type Item = Description & Transfer & { offer?:string; help?:Help|null; enabled:boolean; state:State; status:string; error:string; settings:Setting[]; panel:Row[] }
type Request = { action:'download'; id:string; version:string; installed?:string } | { action:'confirm'|'cancel'; token:string } | { action:'list'|'add'|'openlogs'|'clear'|'restart' } | { action:'enable'; id:string; on:boolean } | { action:'remove'; id:string } | { action:'set'; id:string; key:string; value:Setting['value'] } | { action:'press'; id:string; button:string } | { action:'openhelp'; id:string; index:number }
declare global { interface Window { casterPlugins?:(request:Request) => void } }
const states: Record<State,string> = {
  running: msg('Running'),
  failed: msg('Stopped after an error'),
  outdated: msg('Needs a CasterWall update'),
  off: msg('Off'),
  restart: msg('Applies after restart'),
}
const offers = ref<Offer[]>([])
const downloading = ref(false)
const items = ref<Item[]>([])
const dialog = ref<HTMLDialogElement>()
const clearing = ref<HTMLDialogElement>()
const addButton = ref<HTMLButtonElement>()
const selected = ref('')
const item = computed(() => items.value.find(entry => entry.id === selected.value))
const review = ref<Review>()
const props = defineProps<{ active:boolean; followed?:Follow[]; scroller?:HTMLElement }>()
const emit = defineEmits<{ opened:[]; browseCatalog:[] }>()
let opener:HTMLElement | undefined
let previousScroll = 0
const seenReviews = new Set<string>()
const restart = ref(false)
const message = ref('')
const loaded = ref(false)
const removing = ref('')
let removeButton:HTMLButtonElement | undefined
function cancelRemoval() {
  removing.value = ''
  removeButton?.focus({ preventScroll:true })
  removeButton = undefined
}
function leaveRemoval(event:Event) {
  if (removing.value && !removeButton?.parentElement?.contains(event.target as Node)) {
    removing.value = ''
    removeButton = undefined
  }
}
function toggleRemoval(id:string, event:MouseEvent) {
  if (removing.value === id) return cancelRemoval()
  removing.value = id
  removeButton = event.currentTarget as HTMLButtonElement
  removeButton.focus({ preventScroll:true })
}
function remove(id:string) {
  if (removing.value !== id) return
  cancelRemoval()
  send({ action:'remove', id })
}
function removalLabel(entry:Item) {
  return removing.value === entry.id ? t('Cancel removal of {a}', { a:entry.name }) : t('Remove {a}', { a:entry.name })
}
function confirmLabel(entry:Item) {
  return t('Confirm removal of {a}. This deletes its files, credentials and stored data. Settings are kept.', { a:entry.name })
}
const confirming = ref('')
const restarting = ref(false)
const log = ref<Line[]>([])
const lines = computed(() => [...log.value].reverse())
const pad = (value:number) => String(value).padStart(2, '0')
function clock(at:number) {
  const time = new Date(at)
  return `${pad(time.getHours())}:${pad(time.getMinutes())}:${pad(time.getSeconds())}`
}
function day(at:number) {
  const time = new Date(at)
  return `${time.getFullYear()}-${pad(time.getMonth() + 1)}-${pad(time.getDate())}`
}
async function copy() {
  const text = log.value.map(line => `${day(line.at)} ${clock(line.at)} [${line.plugin}] ${line.text}`).join('\n')
  try {
    await navigator.clipboard.writeText(text)
    message.value = t('Copied the plugin log.')
  } catch {
    message.value = t('Could not copy the plugin log.')
  }
}
const filters = reactive<Record<string,string>>({})
const drafts = reactive<Record<string,string>>({})
const available = ref(false)
const send = (request:Request) => window.casterPlugins?.(request)
function list() {
  cancelRemoval()
  available.value = !!window.casterPlugins
  send({ action:'list' })
}
function details(id:string, event:MouseEvent) {
  opener = event.currentTarget as HTMLElement
  previousScroll = props.scroller?.scrollTop ?? 0
  selected.value = id
  emit('opened')
}
async function back(restore = true) {
  if (!selected.value) return
  selected.value = ''
  confirming.value = ''
  const button = opener
  opener = undefined
  if (!restore) return
  await nextTick()
  const target = button?.isConnected ? button : addButton.value
  props.scroller?.scrollTo(0,previousScroll)
  target?.focus({ preventScroll:true })
  target?.scrollIntoView({ block:'nearest' })
}
defineExpose({ name:computed(() => item.value?.name), back })
async function preview(event:Event) {
  const pending = (event as CustomEvent<Review>).detail
  if (!pending.token || seenReviews.has(pending.token)) return
  seenReviews.add(pending.token)
  if (!addButton.value?.getClientRects().length || review.value || item.value || dialog.value?.open || clearing.value?.open) {
    send({ action:'cancel', token:pending.token })
    return
  }
  cancelRemoval()
  review.value = pending
  await nextTick()
  if (review.value && dialog.value) {
    dialog.value.showModal()
    dialog.value.querySelector('.plugin-details')?.scrollTo(0,0)
  }
}
function close(install = false) {
  const pending = review.value
  review.value = undefined
  dialog.value?.close()
  if (pending) send({ action:install ? 'confirm' : 'cancel', token:pending.token })
  addButton.value?.focus()
}
function closed() {
  if (!dialog.value?.open && review.value) close()
}
function dismiss() {
  cancelRemoval()
  if (review.value) close()
  back(false)
  clearing.value?.close()
}
const draft = (item:Item, setting:Setting) => `${item.id}:${setting.key}`
function set(item:Item, setting:Setting, event:Event) {
  const input = event.target as HTMLInputElement
  const value = setting.type === 'toggle' ? input.checked : setting.type === 'number' ? Number(input.value) : input.value
  delete drafts[draft(item, setting)]
  if (setting.type === 'number' && (!Number.isInteger(value) || (value as number) < setting.min! || (value as number) > setting.max!)) {
    input.value = String(setting.value)
    return
  }
  save(item, setting, value)
}
function save(item:Item, setting:Setting, value:Setting['value']) {
  setting.value = value
  send({ action:'set', id:item.id, key:setting.key, value })
}
function press(item:Item, row:Extract<Row, { type:'button' }>) {
  const target = `${item.id}:${row.id}`
  if (row.confirm && confirming.value !== target) {
    confirming.value = target
    return
  }
  confirming.value = ''
  send({ action:'press', id:item.id, button:row.id })
}
function update(event:Event) {
  const detail = (event as CustomEvent<{ items:Item[]; available?:Offer[]; downloading?:boolean; restart:boolean; message:string|null; refresh?:boolean; log?:Line[] }>).detail
  if (removing.value) {
    const index = items.value.findIndex(entry => entry.id === removing.value)
    const previous = items.value[index]
    const next = detail.items[index]
    if (!detail.refresh || !next || next.id !== previous.id || next.version !== previous.version || next.name !== previous.name || next.author !== previous.author) cancelRemoval()
  }
  const lostFocus = document.activeElement?.closest('tr[data-plugin]')?.getAttribute('data-plugin')
  offers.value = detail.available ?? []
  downloading.value = !!detail.downloading
  items.value = detail.items
  if (lostFocus && !detail.items.some(entry => entry.id === lostFocus)) nextTick(() => addButton.value?.focus({ preventScroll:true }))
  log.value = detail.log ?? []
  if (selected.value && !item.value) back()
  restart.value = detail.restart
  if (!detail.restart) restarting.value = false
  if (!detail.refresh) message.value = detail.message ?? ''
  loaded.value = true
  if (!detail.items.some(item => item.panel.some(row => row.type === 'button' && `${item.id}:${row.id}` === confirming.value))) confirming.value = ''
}
onMounted(() => {
  window.addEventListener('focusin', leaveRemoval)
  window.addEventListener('pointerdown', leaveRemoval)
  window.addEventListener('cw-plugins', update)
  window.addEventListener('cw-plugin-review', preview)
  window.addEventListener('cw-about', dismiss)
  window.addEventListener('pagehide', dismiss)
  window.addEventListener('cw-ready', list)
  list()
})
onBeforeUnmount(() => {
  dismiss()
  window.removeEventListener('focusin', leaveRemoval)
  window.removeEventListener('pointerdown', leaveRemoval)
  window.removeEventListener('cw-plugins', update)
  window.removeEventListener('cw-plugin-review', preview)
  window.removeEventListener('cw-about', dismiss)
  window.removeEventListener('pagehide', dismiss)
  window.removeEventListener('cw-ready', list)
})
watch(locale, list)
watch(() => props.active, active => { if (active) list() })
</script>

<template>
  <section v-if="item" class="plugin-details" :aria-label="t('Plugin details')">
    <PluginInfo :info="item" :error="item.error">
      <span class="plugin-state" :data-state="item.state">{{ t(states[item.state]) }}</span>
      <small v-if="item.state === 'running' && item.status" class="plugin-runtime-status" role="status"><Activity :size="14" aria-hidden="true"/>{{ item.status }}</small>
      <template #setup>
        <section v-if="item.help && item.state !== 'outdated'" class="plugin-help">
          <h2><CircleQuestionMark :size="17" aria-hidden="true"/>{{ t('Setup') }}</h2>
          <button v-for="link in item.help.links" :key="link.index" type="button"
            @click="send({ action:'openhelp', id:item.id, index:link.index })">
            <ExternalLink :size="16" aria-hidden="true"/><span>{{ link.label }}</span><small><bdi>{{ link.domain }}</bdi></small>
          </button>
          <ol><li v-for="(step, index) in item.help.steps" :key="index">{{ step }}</li></ol>
        </section>
      </template>
    </PluginInfo>
    <template v-if="item.settings.length">
      <h2>{{ t('Settings') }}</h2>
      <component :is="['choice','channels','rules'].includes(setting.type) ? 'div' : 'label'" v-for="setting in item.settings" :key="setting.key" class="plugin-setting" :data-setting="setting.key">
        <span>{{ setting.label }}<small v-if="setting.hint">{{ setting.hint }}</small></span>
        <PluginFields v-if="setting.type === 'channels' || setting.type === 'rules'" :setting="setting" :settings="item.settings" :followed="followed" @save="save(item,setting,$event)"/>
        <input v-else-if="setting.type === 'toggle'" type="checkbox" :checked="setting.value === true" @change="set(item, setting, $event)">
        <input v-else-if="setting.type === 'number'" type="number" :min="setting.min ?? undefined" :max="setting.max ?? undefined" :value="drafts[draft(item, setting)] ?? setting.value" @input="drafts[draft(item, setting)] = ($event.target as HTMLInputElement).value" @change="set(item, setting, $event)">
        <div v-else-if="setting.presentation === 'segmented'" class="plugin-segments" role="radiogroup" :aria-label="setting.label">
          <label v-for="option in setting.options" :key="option.value">
            <input type="radio" :name="setting.key" :value="option.value" :checked="setting.value === option.value" @change="save(item, setting, option.value)">
            <span>{{ option.label }}</span>
          </label>
        </div>
        <ChoiceSelect v-else-if="setting.type === 'choice'" :label="setting.label" :options="setting.options" :value="String(setting.value)" @choose="save(item, setting, $event)"/>
        <input v-else :type="setting.type === 'password' ? 'password' : 'text'" autocomplete="off" :maxlength="setting.max ?? 200" :value="drafts[draft(item, setting)] ?? setting.value" @input="drafts[draft(item, setting)] = ($event.target as HTMLInputElement).value" @change="set(item, setting, $event)">
        <small v-if="setting.unit">{{ setting.unit }}</small>
      </component>
    </template>
    <div v-if="item.panel.length" class="plugin-panel">
      <template v-for="(row, index) in item.panel" :key="index">
        <p v-if="row.type === 'text'" :data-tone="row.tone">{{ row.text }}</p>
        <p v-else-if="row.type === 'code'" class="plugin-code">{{ row.text }}</p>
        <template v-else-if="row.type === 'button'">
          <span v-if="confirming === `${item.id}:${row.id}`" class="plugin-confirming">{{ row.confirm }} <button class="plugin-confirm" :data-button="row.id" @click="press(item, row)">{{ row.label }}</button> <button @click="confirming = ''">{{ t('Cancel') }}</button></span>
          <button v-else :data-button="row.id" @click="press(item, row)">{{ row.label }}</button>
        </template>
        <PluginList v-else-if="row.type === 'list'" :key="row.title" :row="row" v-model:filter="filters[item.id + ':' + index + ':' + row.title]" />
      </template>
    </div>
    <p role="status">{{ message }}</p>
  </section>
  <div v-show="!item">
    <div class="plugin-heading">
      <h2>{{ t('Installed plugins') }}</h2>
      <span class="plugin-actions">
        <button type="button" :aria-label="t('Browse official plugins')" :title="t('Browse official plugins')" @click="emit('browseCatalog')"><ExternalLink :size="17" aria-hidden="true"/></button>
        <button ref="addButton" :disabled="!available || downloading" @click="send({ action:'add' })">{{ t('Add plugin') }}</button>
      </span>
    </div>
    <div class="group plugin-group">
      <table v-if="items.length" class="plugin-table" :aria-label="t('Installed plugins')">
        <thead><tr>
          <th>{{ t('Plugin name') }}</th>
          <th>{{ t('Plugin author') }}</th>
          <th>{{ t('Version') }}</th>
          <th>{{ t('Status') }}</th>
          <th>{{ t('Enabled') }}</th>
          <th class="plugin-actions-heading"><span>{{ t('Actions') }}</span></th>
        </tr></thead>
        <tbody>
          <tr v-for="entry in items" :key="entry.id" :data-plugin="entry.id">
            <td><button class="plugin-name" @click="details(entry.id, $event)">{{ entry.name }}</button></td>
            <td><bdi>{{ entry.author || t('Not provided') }}</bdi></td>
            <td class="plugin-version">{{ entry.version }}</td>
            <td>
              <span class="plugin-state" :data-state="entry.state">{{ t(states[entry.state]) }}</span>{{ ' ' }}
              <small v-if="entry.downloadError" class="plugin-error" role="alert">{{ entry.downloadError }}</small>
              <small v-else-if="entry.progress" class="plugin-runtime-status" role="status">{{ entry.progress }}</small>
              <small v-else-if="entry.state === 'running' && entry.status" class="plugin-runtime-status" role="status"><Activity :size="14" aria-hidden="true"/>{{ entry.status }}</small>
              <small v-if="(entry.state === 'failed' || entry.state === 'outdated') && entry.error" class="plugin-error">{{ entry.error }}</small>
            </td>
            <td><input type="checkbox" :aria-label="t('Enable {a}', { a: entry.name })" :checked="entry.enabled" @change="send({ action:'enable', id:entry.id, on:!entry.enabled })"></td>
            <td>
              <div class="plugin-removal settings-icon-actions" @keydown.esc.stop.prevent="cancelRemoval">
                <EditAction :class="{'plugin-gear-hidden':removing === entry.id}" :label="t('Settings for {a}', { a:entry.name })" @click="details(entry.id, $event)">
                  <Settings :size="17" aria-hidden="true"/>
                </EditAction>
                <EditAction key="remove" :disabled="downloading" :title="removalLabel(entry)" :aria-label="removalLabel(entry)" @click="toggleRemoval(entry.id, $event)">
                  <Trash v-if="removing !== entry.id" :size="17" aria-hidden="true"/>
                </EditAction>
                <EditAction v-if="entry.offer && removing !== entry.id" class="plugin-update" :disabled="downloading" :label="t('Update {a} to {b}', { a:entry.name, b:entry.offer })" @click="send({ action:'download', id:entry.id, version:entry.offer, installed:entry.version })">
                  <RefreshCw :size="17" aria-hidden="true"/>
                </EditAction>
                <EditAction v-if="removing === entry.id" save type="button" :title="confirmLabel(entry)" :aria-label="confirmLabel(entry)" @click="remove(entry.id)"/>
              </div>
            </td>
          </tr>
        </tbody>
      </table>
      <div v-if="loaded && !items.length" class="row">{{ t('No plugins installed.') }}</div>
      <div v-if="!available" class="row">{{ t('Plugins are available in the desktop app.') }}</div>
      <div v-else-if="restart" class="row plugin-restarting">
        <span><strong role="status">{{ t('Restart CasterWall to apply plugin changes.') }}</strong><small>{{ t('Streams and chat will be interrupted.') }}</small></span>
        <button v-if="!restarting" :disabled="downloading" @click="restarting = true">{{ t('Restart now') }}</button>
        <span v-else class="plugin-actions">
          <button class="plugin-confirm" :disabled="downloading" @click="send({ action:'restart' })">{{ t('Restart CasterWall') }}</button>
          <button @click="restarting = false">{{ t('Cancel') }}</button>
        </span>
      </div>
    </div>
    <p role="status">{{ message }}</p>
    <template v-if="offers.length">
      <h2>{{ t('Available plugins') }}</h2>
      <div class="group plugin-group">
        <div v-for="offer in offers" :key="offer.id" class="row plugin-offer">
          <span><strong>{{ offer.name }}</strong> {{ offer.offer }}
            <small>{{ offer.summary }}</small>
            <small v-if="offer.progress" role="status">{{ offer.progress }}</small>
            <small v-if="offer.downloadError" role="alert">{{ offer.downloadError }}</small>
          </span>
          <EditAction :disabled="downloading" :label="t('Download and review {a}', { a:offer.name })" @click="send({ action:'download', id:offer.id, version:offer.offer })">
            <Download :size="17" aria-hidden="true"/>
          </EditAction>
        </div>
      </div>
    </template>
    <dialog ref="dialog" class="about-dialog plugin-dialog" aria-labelledby="plugin-title" @close="closed" @cancel.prevent="close()" @keydown.esc.prevent="close()" @keydown.stop>
      <template v-if="review">
        <div class="plugin-dialog-heading">
          <h2 class="plugin-dialog-title" id="plugin-title">{{ review.additionalPermissions ? t('Review plugin update') : t('Review plugin') }}</h2>
          <button :aria-label="t('Close')" :title="t('Close')" @click="close()"><X :size="18" aria-hidden="true"/></button>
        </div>
        <div class="plugin-details" tabindex="0" role="region" aria-labelledby="plugin-title">
          <p v-if="review.replacement" class="plugin-warning" role="alert">{{ review.replacement }}</p>
          <strong class="plugin-title">{{ review.name }}</strong>
          <PluginInfo :info="review" :additional="review.additionalPermissions"/>
        </div>
        <p class="plugin-trust">{{ t('CasterWall checks the file format and declared permissions. It does not verify the author. Only install plugins from sources you trust.') }}</p>
        <footer class="plugin-actions">
          <button @click="close()">{{ t('Cancel') }}</button>
          <button class="plugin-primary" @click="close(true)">{{ review.additionalPermissions ? t('Allow and update') : t('Add plugin') }}</button>
        </footer>
      </template>
    </dialog>
    <section class="plugin-journal">
      <div class="plugin-heading">
        <h2>{{ t('Plugin log') }}</h2>
        <span class="plugin-actions">
          <button :disabled="!lines.length" :title="t('Copy')" :aria-label="t('Copy')" @click="copy"><Copy :size="17" aria-hidden="true"/></button>
          <button :disabled="!available" :title="t('Open log folder')" :aria-label="t('Open log folder')" @click="send({ action:'openlogs' })"><Folder :size="17" aria-hidden="true"/></button>
          <button :disabled="!available" :title="t('Clear logs')" :aria-label="t('Clear logs')" @click="clearing?.showModal()"><Trash :size="17" aria-hidden="true"/></button>
        </span>
      </div>
      <dialog ref="clearing" class="about-dialog" @keydown.stop aria-labelledby="clear-title">
        <h2 class="plugin-dialog-title" id="clear-title">{{ t('Clear logs') }}</h2>
        <p>{{ t('Delete all live messages and saved plugin logs from the active data folder?') }}</p>
        <div class="plugin-actions">
          <button autofocus @click="clearing?.close()">{{ t('Cancel') }}</button>
          <button class="plugin-confirm" @click="clearing?.close(); send({ action:'clear' })">{{ t('Clear logs') }}</button>
        </div>
      </dialog>
      <div class="group">
        <div class="row plugin-log">
          <ol v-if="lines.length">
            <li v-for="(line, index) in lines" :key="lines.length - index"><time>{{ clock(line.at) }}</time> <span>[{{ line.plugin }}]</span> {{ line.text }}</li>
          </ol>
          <span v-else>{{ t('No log lines yet.') }}</span>
        </div>
      </div>
    </section>
  </div>
</template>

<style>
.preferences .plugin-help { margin:12px 0; padding:8px 12px; border:1px solid var(--border); border-radius:8px; overflow-wrap:anywhere; }
.preferences .plugin-help h2, .preferences .plugin-help button { display:flex; align-items:center; flex-wrap:wrap; gap:6px; }
.preferences .plugin-help button { max-width:100%; text-align:start; }
.preferences .plugin-help button small { opacity:.8; }
.preferences .plugin-help ol { margin:8px 0 0; padding-inline-start:24px; }
.preferences .plugin-help li + li { margin-top:4px; }
.preferences .plugin-heading, .preferences .plugin-dialog-heading { display:flex; align-items:center; justify-content:space-between; gap:8px; }
.preferences .plugin-heading { margin:18px 0 8px; }
.preferences .plugin-heading h2 { margin:0; }
.preferences .plugin-dialog-title { margin:0; font-size:17px; color:inherit; }
.preferences .plugin-heading button, .preferences .plugin-dialog-heading button { display:grid; place-items:center; padding:6px 8px; }
.preferences .plugin-heading .plugin-actions { gap:4px; max-width:none; }
.preferences .group.plugin-group { padding:0 10px; }
.preferences .plugin-table { width:100%; table-layout:fixed; border-collapse:collapse; font-size:13px; overflow-wrap:anywhere; }
.preferences .plugin-table :is(th,td) { text-align:left; padding:10px 4px; }
.preferences .plugin-table th { color:var(--muted); font-size:12px; font-weight:500; }
@media (min-width:701px) {
  .preferences .plugin-table :is(th,td):first-child { width:24%; }
  .preferences .plugin-table :is(th,td):nth-child(3) { width:14%; }
  .preferences .plugin-table :is(th,td):nth-child(5) { width:60px; }
  .preferences .plugin-table :is(th,td):last-child { width:122px; }
}
@media (min-width:1000px) {
  .preferences .plugin-table { table-layout:auto; }
  .preferences .plugin-table :is(th,td):is(:first-child,:nth-child(3)) { width:auto; }
  .preferences .plugin-table .plugin-runtime-status { display:inline-flex; vertical-align:middle; }
}
.preferences .plugin-table :is(th,td):nth-last-child(-n+2) { text-align:center; }
.preferences .plugin-table th.plugin-actions-heading { text-align:start; }
.preferences .plugin-actions-heading span { display:block; width:114px; text-align:center; }
.preferences .plugin-removal { grid-template-columns:repeat(3,34px); }
.preferences .plugin-offer small { display:block; overflow-wrap:anywhere; }
.preferences .plugin-offer [role=alert] { color:var(--plugin-error-text); }
.preferences .plugin-removal button.plugin-update { color:var(--accent); }
.preferences .plugin-gear-hidden { visibility:hidden; }
@media (max-width:700px) {
  .preferences .plugin-table { width:calc(100% + 16px); margin-inline:-8px; }
  .preferences .plugin-table tr { display:grid; grid-template-columns:1fr 1fr 52px 122px; align-items:center; padding-block:6px; }
  .preferences .plugin-table tr > :is(th,td) { padding:2px 4px; }
  .preferences .plugin-table tr > :nth-child(5), .preferences .plugin-table tr > :last-child { grid-row:1 / 3; }
  .preferences .plugin-table tr > :nth-child(5) { grid-column:3; }
  .preferences .plugin-table tr > :last-child { grid-column:4; }
}
.preferences .plugin-table tbody tr { border-top:1px solid var(--section-divider); }
.preferences .plugin-table button.plugin-name { padding:5px 0; border:none; background:none; font-weight:600; text-align:left; overflow-wrap:anywhere; white-space:normal; }
.preferences .plugin-table button.plugin-name:hover { text-decoration:underline; }
.preferences .plugin-table .plugin-error, .preferences .plugin-details .plugin-error { display:block; color:var(--plugin-error-text); user-select:text; }
.preferences .plugin-dialog { width:min(600px,calc(100% - 32px)); max-height:calc(100% - 32px); padding:18px; overflow-wrap:anywhere; }
.preferences .plugin-dialog[open] { display:flex; flex-direction:column; gap:12px; }
.preferences .plugin-dialog .plugin-details { min-height:0; overflow:auto; overscroll-behavior:contain; scrollbar-width:thin; scrollbar-color:var(--panel-scrollbar) transparent; }
.preferences .plugin-details { overflow-wrap:anywhere; padding:16px 20px; background:var(--panel-detail-surface); border:1px solid var(--border); border-radius:9px; container-type:inline-size; user-select:text; }
.preferences .plugin-details h2 { margin:16px 0 5px; }
.preferences .plugin-title { font-size:18px; }
.preferences .plugin-meta { display:flex; flex-wrap:wrap; gap:4px 16px; margin:4px 0 10px; color:var(--muted); font-size:13px; }
.preferences .plugin-details p, .preferences .plugin-permissions { color:var(--panel-detail-text); font-size:14px; margin:4px 0; }
.preferences .plugin-permissions { padding-left:18px; }
.preferences .plugin-details .plugin-warning { padding:10px; margin:0 0 12px; border-left:3px solid var(--accent); background:var(--plugin-warning-surface); color:var(--accent); }
.preferences .plugin-dialog .plugin-trust { margin:0; }
.preferences .options .plugin-primary { background:var(--accent); color:var(--background); }
.preferences .options .plugin-primary:hover { background:var(--primary-hover); }
.preferences .options .plugin-confirm { color:var(--plugin-error-text); }
.preferences :is(.plugin-dialog, .plugin-panel) button { max-width:100%; white-space:normal; overflow-wrap:anywhere; }
.preferences .plugin-restarting { flex-wrap:wrap; overflow-wrap:anywhere; }
.preferences .plugin-restarting > span:first-child { flex:1 1 240px; }
.preferences .row.plugin-restarting { margin:0 -10px; padding:14px 10px; background:var(--plugin-warning-surface); border-radius:0 0 10px 10px; color:var(--accent); }
.preferences .plugin-restarting .plugin-actions { max-width:100%; }
@container (max-width:380px) {
  .preferences .plugin-details .plugin-setting { flex-wrap:wrap; gap:6px; }
  .preferences .plugin-details .plugin-setting > span { flex-basis:100%; }
  .preferences .plugin-details .plugin-setting input { max-width:100%; }
  .preferences .plugin-details .plugin-setting .choice-trigger { margin-left:0; }
}
.preferences .plugin-version { color:var(--muted); font-size:12px; }
.preferences .plugin-notice, .preferences .plugin-privacy p { white-space:pre-line; }
.preferences .plugin-privacy { margin:6px 0; }
.preferences .plugin-restarting small { display:block; color:var(--muted); font-size:12px; }
.preferences .plugin-log ol { width:100%; max-height:260px; margin:0; padding:0; overflow:auto; list-style:none; font-size:12px; font-family:ui-monospace, SFMono-Regular, Consolas, monospace; user-select:text; }
.preferences .plugin-log li { padding:2px 0; overflow-wrap:anywhere; white-space:pre-wrap; }
.preferences .plugin-log :is(time, li > span) { color:var(--muted); }
.preferences .plugin-log li > span { color:var(--accent); }
.preferences .plugin-runtime-status { display:flex; align-items:center; gap:.35rem; overflow-wrap:anywhere; }
.preferences .plugin-runtime-status svg { flex-shrink:0; }
.preferences .plugin-state[data-state=running] { color:var(--plugin-success-text); }
.preferences .plugin-state[data-state=failed], .preferences .plugin-state[data-state=outdated] { color:var(--plugin-error-text); overflow-wrap:anywhere; }
.preferences .plugin-state[data-state=restart] { color:var(--accent); }
.preferences .plugin-setting { display:flex; align-items:center; justify-content:space-between; gap:18px; min-height:40px; padding:6px 0; border-top:1px solid var(--section-divider); }
.preferences .plugin-setting:has(.plugin-rules) { display:grid; grid-template-columns:minmax(0,1fr); gap:8px; }
.preferences .plugin-setting small { display:block; color:var(--muted); font-size:12px; }
.preferences .plugin-setting :is(input[type=number],input[type=text],input[type=password]) { min-width:0; padding:4px; border:1px solid var(--border); border-radius:5px; }
.preferences .plugin-setting > span { flex:1 1 0; min-width:0; }
.preferences .plugin-setting :is(input[type=text],input[type=password]) { flex:0 0 200px; width:200px; }
.preferences .plugin-setting input[type=number] { width:96px; }
.preferences .plugin-actions { display:flex; flex:none; flex-wrap:wrap; justify-content:flex-end; align-items:center; gap:10px; max-width:45%; }
.preferences dialog .plugin-actions { max-width:100%; }
.preferences .plugin-actions button { padding:5px 7px; }
.preferences .plugin-panel { padding:8px 0 2px; border-top:1px solid var(--section-divider); }
.preferences .plugin-panel p { margin:4px 0; }
.preferences .plugin-panel [data-tone=muted] { color:var(--muted); }
.preferences .plugin-panel [data-tone=alert] { color:var(--plugin-error-text); }
.preferences .plugin-panel button { margin:4px 8px 4px 0; padding:5px 7px; }
.preferences .plugin-code { font-size:18px; letter-spacing:.12em; color:var(--accent); user-select:text; }
.preferences .plugin-confirming { display:block; }
.preferences .plugin-setting:has(.choice-trigger,.plugin-segments) { flex-wrap:wrap; row-gap:6px; }
.preferences .plugin-setting:has(.choice-trigger,.plugin-segments) > span { min-width:min(110px,100%); }
.plugin-segments { display:flex; flex-wrap:wrap; max-width:100%; padding:3px; gap:2px; background:var(--background); border:1px solid var(--border); border-radius:9px; }
.plugin-segments label { position:relative; flex:auto; min-width:0; cursor:pointer; }
.plugin-segments input { position:absolute; inset:0; width:100%; height:100%; margin:0; opacity:0; cursor:pointer; }
.plugin-segments span { display:block; padding:4px 12px; text-align:center; border-radius:6px; font-size:13px; color:var(--muted); }
.plugin-segments label:hover span { background:var(--control-hover); }
.plugin-segments input:checked + span { background:var(--segment-selected-surface); color:var(--accent); box-shadow:0 1px 3px var(--shadow-subtle); font-weight:600; }
.plugin-segments input:focus-visible + span { outline:2px solid var(--accent); }
</style>
