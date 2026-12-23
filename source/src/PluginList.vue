<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { t } from './i18n'

type Metric = { label:string; value:string }
type Entry = {
  title:string
  note?:string
  value?:string
  detail?:string
  time?:string
  tone?:'plain'|'positive'|'negative'|'alert'
  metrics?:Metric[]
}
export type ListRow = {
  type:'list'
  title:string
  empty?:string
  search?:boolean
  collapsible?:boolean
  presentation?:'plain'|'summary'|'record'
  items:Entry[]
}

const props = defineProps<{ row:ListRow }>()
const filter = defineModel<string>('filter', { default:'' })
const open = ref(false)
const permanent = computed(() => props.row.collapsible === false)
const query = computed(() => filter.value.trim().toLowerCase())
const valid = computed(() => {
  const row = props.row
  return (row.presentation === undefined || ['plain','summary','record'].includes(row.presentation))
    && label(row.title) && text(row.empty, 200)
    && (row.search === undefined || typeof row.search === 'boolean')
    && (row.collapsible === undefined || typeof row.collapsible === 'boolean')
    && Array.isArray(row.items) && row.items.length <= 200 && row.items.every(entry =>
      entry && label(entry.title) && [entry.note, entry.value, entry.detail].every(field => text(field, 200))
      && (entry.tone === undefined || ['plain','positive','negative','alert'].includes(entry.tone))
      && text(entry.time, 32) && (!entry.time || row.presentation === 'record')
      && (entry.metrics === undefined || (row.presentation === 'summary' && Array.isArray(entry.metrics)
        && entry.metrics.length <= 3 && entry.metrics.every(metric => metric && label(metric.label) && label(metric.value)))))
})
const shown = computed(() => {
  const wanted = query.value
  if (!wanted) return props.row.items
  const matches = (field?:string) => field?.toLowerCase().includes(wanted)
  return props.row.items.filter(entry =>
    [entry.title, entry.note, entry.value, entry.detail, entry.time].some(matches)
    || entry.metrics?.some(metric => matches(metric.label) || matches(metric.value)))
})

function text(field:string|undefined, limit:number) {
  return field === undefined || (typeof field === 'string' && field.length <= limit * 2
    && (field.length <= limit || [...field].length <= limit) && !/[\p{Cc}\u200b-\u200f\u202a-\u202e\u2066-\u2069\ufeff]/u.test(field))
}
function label(field:string) {
  return text(field, 80) && !!field?.trim()
}
watch(() => props.row.search && props.row.items?.length, searchable => {
  if (!searchable) filter.value = ''
}, { immediate:true })
</script>

<template>
  <component :is="permanent ? 'section' : 'details'" v-if="valid" class="plugin-list" :data-view="row.presentation" @toggle="open = ($event.target as HTMLDetailsElement).open">
    <component :is="permanent ? 'h3' : 'summary'">{{ row.title }} <span>{{ row.items.length }}</span></component>
    <template v-if="permanent || open">
      <input v-if="row.search && (permanent || row.items.length)" :disabled="!row.items.length" v-model="filter" type="search" autocomplete="off" :maxlength="200" :aria-label="t('Filter this list')" :placeholder="t('Filter this list')">
      <p v-if="!row.items.length" role="status">{{ row.empty || t('No items yet.') }}</p>
      <p v-else-if="!shown.length" role="status">{{ t('No matching items.') }}</p>
      <ul v-else>
        <li v-for="(entry, index) in shown" :key="index">
          <span class="entry-name">
            <strong :title="entry.title">{{ entry.title }}</strong> <small v-if="entry.note">{{ entry.note }}</small>
            <small v-if="entry.detail && row.presentation !== 'record'" class="detail">{{ entry.detail }}</small>
          </span>
          <small v-if="entry.time" class="stamp">{{ entry.time }}</small>
          <span v-if="entry.value || (entry.detail && row.presentation === 'record')" class="result" :data-tone="entry.tone">
            {{ entry.value }}
            <small v-if="entry.detail && row.presentation === 'record'" class="detail">{{ entry.detail }}</small>
          </span>
          <dl v-if="entry.metrics?.length">
            <div v-for="(metric, position) in entry.metrics" :key="position">
              <dt>{{ metric.label }}</dt>
              <dd>{{ metric.value }}</dd>
            </div>
          </dl>
        </li>
      </ul>
    </template>
  </component>
</template>

<style scoped>
.plugin-list { margin:8px 0; font-variant-numeric:tabular-nums; overflow-wrap:anywhere; }
summary { padding:4px 0; cursor:pointer; font-weight:600; }
h3 { margin:0; padding:4px 0; font-size:inherit; font-weight:600; }
summary span, h3 span { padding:1px 7px; border-radius:9px; background:var(--section-divider); font-size:12px; }
input[type=search] { width:100%; margin:4px 0; font-size:13px; }
.plugin-list p, small, dt { color:var(--muted); font-size:12px; }
.plugin-list p { padding:10px; text-align:center; background:var(--background); border-radius:6px; }
.preferences .plugin-list ul { max-height:280px; margin:2px 0; padding:0; overflow:auto; list-style:none; color:inherit; font-size:13px; user-select:text; }
li { display:flex; align-items:center; gap:10px; padding:7px 4px; border-top:1px solid var(--section-divider); line-height:1.4; }
.entry-name { flex:1; min-width:0; }
.detail, [data-view=record] .entry-name small { display:block; }
.result { max-width:44%; text-align:right; }
.stamp { max-width:26%; text-align:center; text-wrap:balance; }
[data-view=record] .result { width:32%; font-weight:600; }
.result small { font-weight:400; }
.result[data-tone=positive] { color:var(--plugin-success-text); }
.result[data-tone=negative], .result[data-tone=alert] { color:var(--plugin-error-text); }
[data-view=summary] li { flex-wrap:wrap; gap:6px; background:var(--background); border:1px solid var(--border); border-radius:8px; margin:4px 0; padding:8px 10px; }
[data-view=summary] .result { font-size:12px; }
[data-view=summary] .result:not([data-tone]) { color:var(--accent); }
dl { width:100%; display:grid; grid-auto-flow:column; grid-auto-columns:minmax(0,1fr); margin:0; padding-top:6px; border-top:1px solid var(--section-divider); text-align:right; gap:8px; }
dl div { display:grid; grid-template-rows:1fr auto; }
dd { margin:0; font-size:14px; font-weight:600; }
@container (max-width:410px) {
  dl { display:block; }
  dl div { display:flex; align-items:baseline; justify-content:space-between; gap:8px; }
  dt { text-align:left; }
  dd { flex:none; max-width:55%; }
  [data-view=record] li { flex-wrap:wrap; gap:3px 8px; }
  [data-view=record] .result { width:auto; }
  .stamp { order:3; max-width:none; width:100%; text-align:left; }
  [data-view=summary] .entry-name small { display:block; }
}
@container (max-width:240px) {
  li, [data-view=record] li { flex-direction:column; align-items:stretch; gap:2px; }
  .entry-name strong { display:-webkit-box; -webkit-line-clamp:2; -webkit-box-orient:vertical; overflow:hidden; }
  .result { max-width:100%; }
  .stamp { order:0; }
  [data-view=summary] li { padding:6px; gap:2px; }
  [data-view=summary] .entry-name small { display:inline; }
}
@container (max-width:140px) {
  [data-view=summary] li { padding:4px 2px; }
  dl div { display:block; }
  dd { max-width:100%; }
}
</style>
