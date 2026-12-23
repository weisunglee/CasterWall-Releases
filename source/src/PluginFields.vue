<script setup lang="ts">
import { computed, ref, nextTick } from 'vue'
import { Plus } from 'pulsoicon-vue/icons/plus'
import { Trash } from 'pulsoicon-vue/icons/trash'
import { X } from 'pulsoicon-vue/icons/x'
import { Check } from 'pulsoicon-vue/icons/check'
import { Search } from 'pulsoicon-vue/icons/search'
import EditAction from './EditAction.vue'
import ChoiceSelect from './ChoiceSelect.vue'
import { chatAuthor } from './chatAuthor'
import { t } from './i18n'

export type Follow = { login:string; name:string; avatar:string }
export type Rule = Record<string,string|number>
export type Column = { key:string; label:string } & (
  { type:'channel'; source:string; all:boolean; unique?:boolean } |
  { type:'number'; default:number; min:number; max:number; unit:string } |
  { type:'text'; max:number })
type Setting = { type:string; key:string; value:unknown; columns?:Column[]; max:number|null; hiddenRows?:number }
const props = defineProps<{ setting:Setting; settings:Setting[]; followed?:Follow[] }>()
const emit = defineEmits<{ save:[value:string[]|Rule[]] }>()
const choosing = ref(false)
const search = ref<HTMLInputElement>()
const query = ref('')
const removing = ref(-1)
const channels = computed(() => props.setting.value as string[])
const rows = computed(() => props.setting.value as Rule[])
const full = computed(() => rows.value.length + (props.setting.hiddenRows ?? 0) >= props.setting.max!)
const hiddenLimit = computed(() => full.value && props.setting.hiddenRows
  ? t('Rule limit reached. Hidden rules ({a}) count toward this limit. Reselect their channels to edit or delete them.', {a:props.setting.hiddenRows})
  : undefined)
const drafts = ref<Record<string,string>>({})
const columns = computed(() => props.setting.columns ?? [])
const profiles = computed(() => new Map(props.followed?.map(c => [c.login,c])))
const label = (login:string) => chatAuthor(profiles.value.get(login)?.name,login)
const matches = computed(() => (props.followed ?? []).filter(c => (c.name+' '+c.login).toLowerCase().includes(query.value.toLowerCase().trim())))
function toggle(login:string) {
  choosing.value = false
  emit('save', channels.value.includes(login) ? channels.value.filter(c => c !== login) : [...channels.value,login])
}
function open() {
  choosing.value = !choosing.value
  query.value = ''
  if (choosing.value) void nextTick(() => search.value?.focus())
}
function taken(column:Extract<Column,{type:'channel'}>, value:string, index = -1) {
  return !!column.unique && rows.value.some((row,i) => i !== index && row[column.key] === value)
}
function options(column:Extract<Column,{type:'channel'}>, index = -1) {
  const list = props.settings.find(s => s.key === column.source)?.value as string[] ?? []
  const items = list.map(value => ({ value,label:label(value),avatar:profiles.value.get(value)?.avatar }))
  if (column.all) items.unshift({value:'*',label:t('All chosen channels'),avatar:undefined})
  return items.map(item => ({...item, disabled:taken(column,item.value,index)}))
}
const initial = computed(() => {
  const row:Rule = {}
  for (const column of columns.value) {
    const value = column.type === 'channel' ? options(column).find(item => !item.disabled)?.value
      : column.type === 'number' ? column.default : ''
    if (value === undefined) return
    row[column.key] = value
  }
  return row
})
function update(i:number,key:string,value:string|number) {
  emit('save',rows.value.map((row,index) => index === i ? {...row,[key]:value} : row))
}
function change(i:number,c:Column,event:Event) {
  const input = event.target as HTMLInputElement
  delete drafts.value[i+":"+c.key]
  if (!input.checkValidity() || c.type === 'number' && !input.value) input.value = String(rows.value[i][c.key])
  else update(i,c.key,c.type === 'number' ? input.valueAsNumber : input.value)
}
function remove(i:number) {
  drafts.value = {}
  removing.value = -1
  emit('save',rows.value.filter((_,index) => index !== i))
}
</script>

<template>
  <div v-if="setting.type === 'channels'" class="plugin-channels" @keydown.esc.stop="choosing = false" @focusout="!($event.currentTarget as HTMLElement).contains($event.relatedTarget as Node) && (choosing = false)">
    <div class="chips">
      <span v-for="login in channels" :key="login">
        <img v-if="profiles.get(login)?.avatar" :src="profiles.get(login)?.avatar" alt="">
        <b v-else>{{ label(login).slice(0,1) }}</b>
        {{ label(login) }}
        <button type="button" :aria-label="t('Remove {a}', {a:label(login)})" @click="toggle(login)"><X :size="14"/></button>
      </span>
      <button type="button" :aria-label="t('Add channel')" :aria-expanded="choosing" @click="open"><Plus :size="17"/></button>
    </div>
    <div v-if="choosing" class="follow-menu" @mousedown.prevent>
      <label><Search :size="16"/><input ref="search" type="search" v-model="query" :aria-label="t('Search followed channels')" :placeholder="t('Search followed channels')" @mousedown.stop></label>
      <button type="button" v-for="c in matches" :key="c.login" :aria-pressed="channels.includes(c.login)" :disabled="channels.length >= setting.max! && !channels.includes(c.login)" @click="toggle(c.login)">
        <img v-if="c.avatar" :src="c.avatar" alt=""><b v-else>{{ label(c.login).slice(0,1) }}</b>
        {{ label(c.login) }}<Check v-if="channels.includes(c.login)" :size="16"/>
      </button>
      <small v-if="!matches.length">{{ t('No matching channels') }}</small>
    </div>
  </div>
  <div v-else class="plugin-rules" @keydown.esc.stop="removing = -1">
    <div class="rule-grid" :style="{gridTemplateColumns:columns.map(c => c.type === 'number' ? '100px' : c.type === 'channel' ? 'minmax(145px, .9fr)' : 'minmax(100px,1fr)').join(' ')+' 80px'}">
      <small v-for="c in columns" :key="c.key">{{ c.label }}</small><span/>
      <template v-for="(row,i) in rows" :key="i">
        <template v-for="c in columns" :key="c.key">
          <ChoiceSelect v-if="c.type === 'channel'" :options="options(c,i)" :value="String(row[c.key])" :label="c.label" :duplicate="taken(c,String(row[c.key]),i)" show-title @choose="update(i,c.key,$event)"/>
          <input v-else-if="c.type === 'text'" type="text" :maxlength="c.max" :aria-label="c.label" :value="drafts[i+':'+c.key] ?? row[c.key]" @input="drafts[i+':'+c.key] = ($event.target as HTMLInputElement).value" @change="change(i,c,$event)">
          <label v-else><input type="number" :min="c.min" :max="c.max" :aria-label="c.label" :value="drafts[i+':'+c.key] ?? row[c.key]" @input="drafts[i+':'+c.key] = ($event.target as HTMLInputElement).value" @change="change(i,c,$event)">{{ c.unit }}</label>
        </template>
        <div class="rule-actions">
          <EditAction :label="removing === i ? t('Cancel') : t('Delete rule')" @click="removing = removing === i ? -1 : i">
            <component :is="removing === i ? X : Trash" :size="17"/>
          </EditAction>
          <EditAction v-if="removing === i" save type="button" :label="t('Confirm rule deletion')" @click="remove(i)"/>
        </div>
      </template>
    </div>
    <small v-if="hiddenLimit" class="hidden-limit">{{ hiddenLimit }}</small>
    <button type="button" :title="hiddenLimit" :aria-description="hiddenLimit" :disabled="full || !initial" :aria-label="t('Add rule')" @click="initial && emit('save',[...rows,initial])"><Plus :size="17"/></button>
  </div>
</template>

<style scoped>
.plugin-channels { flex:3 1 260px; min-width:0; }
.chips, .follow-menu { padding:5px; border:1px solid var(--border); border-radius:8px; background:var(--background); }
.chips, .chips span, .plugin-channels button, .follow-menu label, .rule-grid label, .rule-actions { display:flex; align-items:center; gap:5px; }
.chips { flex-wrap:wrap; }
.chips span { padding:2px 4px; border-radius:18px; background:var(--control-hover); overflow-wrap:anywhere; font-size:13px; }
.plugin-channels :is(img,b) { width:21px; height:21px; border-radius:50%; flex:none; }
.plugin-channels b { display:grid; place-items:center; color:var(--background); background:var(--accent); }
.plugin-channels button, .plugin-rules > button { min-width:0; padding:4px; background:transparent; color:var(--control-text); border:0; }
.plugin-channels button:hover, .plugin-rules > button:hover { background:var(--control-hover); }
.follow-menu { margin-top:6px; max-height:220px; overflow:auto; width:min(310px,100%); }
.follow-menu button { width:100%; text-align:left; }
.follow-menu label { position:sticky; top:0; background:var(--background); }
.follow-menu input { width:100%; min-width:0; }
.follow-menu button svg { margin-left:auto; color:var(--accent); }
.plugin-rules { width:100%; overflow-x:auto; }
.rule-grid { display:grid; gap:7px; align-items:center; }
.preferences .plugin-rules .rule-grid :is(input,button.choice-trigger) { width:100%; min-width:0; margin:0; }
.rule-grid :deep(.choice-trigger::after) { flex:none; }
.rule-actions { justify-content:flex-start; }
.rule-actions :deep(button.edit-action) { min-width:0; box-sizing:border-box; }
.hidden-limit { margin-top:6px; color:var(--muted); }
</style>
