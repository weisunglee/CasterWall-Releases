<script setup lang="ts">
import { t, locale } from './i18n'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import { Bold, Italic, Star, Check, ChevronLeft, Search } from 'pulsoicon-vue'
import { chatPreferencesReady, ensureFont, localName, preferences, savePreferences, useTypography } from './chatPreferences'
import { vFontPreview } from './fontPreview'

import { findFont, fonts, sizes, typography, updateFont, type Target, type Font } from './appearance'
import { playerAvailable } from './player'
import scriptNames from './fontLanguageNames.json'

const props = defineProps<{ target:Target }>()
const emit = defineEmits<{ back:[] }>()
const style = computed(() => typography(props.target))
const { fontClass, fontFamily, fontStatus } = useTypography(style)
const styles = [['bold',t('Bold'),Bold], ['italic',t('Italic'),Italic]] as const
const tabs = [['favorites',t('Favorites')], ['all',t('All fonts')], ['computer',t('Computer fonts')]] as const
const categories:Record<string,string> = {sans:t('Sans serif'), serif:t('Serif'), rounded:t('Rounded'), handwriting:t('Handwriting'), pixel:t('Pixel'), display:t('Display fonts')}
const languages:Record<string,string> = {
  han:t('Chinese characters'), 'chinese-traditional':t('Traditional Chinese'), 'chinese-simplified':t('Simplified Chinese'),
  'chinese-hongkong':t('Hong Kong Chinese'), japanese:t('Japanese'), korean:t('Korean'), latin:t('Latin'),
  cyrillic:t('Cyrillic'), greek:t('Greek'), vietnamese:t('Vietnamese'), arabic:t('Arabic'), thai:t('Thai'),
  hebrew:t('Hebrew'), devanagari:t('Devanagari'), symbols:t('Symbols'), emoji:t('Emoji'), unknown:t('Unconfirmed')
}
for (const [key,name] of Object.entries(scriptNames)) {
  languages[key] ??= locale.value === 'zh-TW' ? name : key.replaceAll('-', ' ').replace(/^./, c => c.toUpperCase())
}
const language = ref('')
const availableCategories = computed(() => Object.fromEntries(Object.entries(categories).filter(([key]) =>
  !language.value || fonts.value.some(font => font.category === key && font.languages?.includes(language.value)))))
watch(language, () => {
  if (!availableCategories.value[category.value]) category.value = ''
})
const installed = shallowRef<Font[]>([])
const tab = ref<typeof tabs[number][0]>('all')
const query = ref('')
const category = ref('')
const cursor = ref(0)
const limit = ref(60)
const feedback = ref('')
const localStatus = ref('')
let reading = false
const input = ref<HTMLInputElement>()
const list = ref<HTMLElement>()
const selected = computed(() => style.value.font === 'huninn' ? 'emfont:jfOpenHuninn' : style.value.font)
const current = computed(() => findFont(selected.value))
const source = computed(() => {
  if (tab.value === 'favorites') return preferences.value.favorites.map(findFont).filter((font):font is Font => !!font)
  if (tab.value === 'computer') return installed.value
  return fonts.value
})
const searchable = computed(() => source.value.map(font => ({
  font, terms:[font.id, font.name, font.alias, font.author, categories[font.category ?? ''], ...(font.languages ?? []).map(key => languages[key] ?? key)].join(' ').toLowerCase()
})))
const filtered = computed(() => {
  const text = query.value.trim().toLowerCase()
  return searchable.value.filter(({font,terms}) => (!category.value || font.category === category.value)
    && (!language.value || font.languages?.includes(language.value)) && terms.includes(text)).map(item => item.font)
})
watch([tab,query,category,language], () => {
  cursor.value = 0
  limit.value = 60
  if (list.value) list.value.scrollTop = 0
})
async function selectTab(value:typeof tab.value) {
  tab.value = value
  category.value = language.value = ''
  if (value !== 'computer' || installed.value.length || reading) return
  reading = true
  localStatus.value = t('Loading fonts…')
  try {
    const response = await fetch('/fonts/installed', {headers:{'X-CasterWall':'fonts'}})
    if (!response.ok) throw Error()
    const names:string[] = await response.json()
    installed.value = [...new Set(names)].filter(name => localName('local:' + name)).sort((a,b) => a.localeCompare(b)).map(name => ({id:'local:' + name,name}))
    localStatus.value = ''
  } catch {
    localStatus.value = t('Could not read computer fonts.')
  } finally {
    reading = false
  }
}
function search(event:Event) {
  query.value = (event.target as HTMLInputElement).value
  if (tab.value === 'favorites' && query.value.trim()) selectTab('all')
}
function move(step:number) {
  const count = filtered.value.length
  if (!count) return
  cursor.value = Math.min(count - 1, Math.max(0, cursor.value + step))
  limit.value = Math.max(limit.value,cursor.value + 1)
  nextTick(() => document.getElementById('choice-' + cursor.value)?.scrollIntoView({block:'nearest'}))
}
function more() {
  const el = list.value
  if (el && el.scrollHeight - el.scrollTop - el.clientHeight < 160) limit.value += 60
}
function favorite(id:string) {
  const values = preferences.value.favorites
  preferences.value.favorites = values.includes(id) ? values.filter(value => value !== id) : [id,...values].slice(0,100)
  savePreferences()
}
let request = 0
async function choose(index:number) {
  if (props.target === 'chat' ? !chatPreferencesReady.value : !playerAvailable.value) return
  const item = filtered.value[index]
  if (!item) return
  const ticket = ++request
  feedback.value = t('Loading {a}…', { a:item.name })
  try {
    await ensureFont(item.id)
    if (ticket !== request) return
    updateFont(props.target,{font:item.id})
    feedback.value = ''
  } catch {
    if (ticket === request) feedback.value = t('Could not load {a}. The previous font was kept.', { a:item.name })
  }
}
onMounted(() => {
  selectTab(preferences.value.favorites.length ? 'favorites' : 'all')
  nextTick(() => input.value?.focus({preventScroll:true}))
})
onBeforeUnmount(() => request++)
</script>

<template>
  <div class="font-page" @keydown.esc.stop.prevent="emit('back')">
    <div class="breadcrumb">
      <button @click="emit('back')"><ChevronLeft :size="15"/>{{ t('Appearance') }}</button>
      <strong>{{ target === 'chat' ? t('Chat font') : t('Interface font') }}</strong>
    </div>
    <div class="panel">
        <div class="tabs">
          <button v-for="[key,label] in tabs" :key="key" :aria-pressed="tab === key" @click="selectTab(key)">{{ label }}</button>
          <select v-if="tab === 'all'" v-model="language" :aria-label="t('Supported language')">
            <option value="">{{ t('All languages') }}</option>
            <option v-for="(label,key) in languages" :key="key" :value="key">{{ label }}</option>
          </select>
        </div>
        <div class="search">
          <Search :size="15"/>
          <input ref="input" id="font-query" autocomplete="off" role="combobox" aria-expanded="true" aria-controls="font-list"
            :aria-label="t('Search fonts…')" :placeholder="t('Search fonts…')" :value="query" @input="search"
            :aria-activedescendant="filtered.length ? 'choice-' + cursor : undefined"
            @keydown.down.prevent="move(1)" @keydown.up.prevent="move(-1)" @keydown.enter.prevent="choose(cursor)">
        </div>
        <div v-if="tab === 'all'" class="chips">
          <button :aria-pressed="!category" @click="category = ''">{{ t('All') }}</button>
          <button v-for="(label,key) in availableCategories" :key="key" :aria-pressed="category === key"
            @click="category = category === key ? '' : key">{{ label }}</button>
        </div>
        <div ref="list" id="font-list" role="listbox" :aria-label="t('Fonts')" @scroll.passive="more">
          <div v-for="(item,i) in filtered.slice(0,limit)" :key="item.id" class="choice" :class="{highlight:i === cursor}" @mousemove="cursor = i">
            <button :id="'choice-' + i" role="option" :disabled="target === 'chat' ? !chatPreferencesReady : !playerAvailable" :aria-selected="item.id === selected" @click="choose(i)">
              <span class="description"><span>{{ item.name }} <Check v-if="item.id === selected" :size="13"/></span>
                <small>{{ [item.id.startsWith('google:') ? 'Google Fonts' : item.id.startsWith('emfont:') ? 'emfont' : '', categories[item.category ?? '']].filter(Boolean).join(' · ') }}</small>
              </span>
              <span v-font-preview="item.id" class="sample" :class="{'chat-font-sans':item.id === 'sans'}">{{ t('Live chat Aa 123') }}</span>
            </button>
            <button :disabled="!chatPreferencesReady" class="favorite" :aria-label="t('Favorite {a}', {a:item.name})" :aria-pressed="preferences.favorites.includes(item.id)" @click="favorite(item.id)">
              <Star :size="16"/>
            </button>
          </div>
          <p v-if="!filtered.length">{{ tab === 'computer' && localStatus || t('No matching fonts.') }}</p>
        </div>
      <div class="footer"><small>{{ filtered.length === 1 ? t('1 font') : t('{a} fonts', {a:filtered.length}) }}</small></div>
    </div>
    <h2>{{ t('Style and preview') }}</h2>
    <fieldset class="font-bar" :disabled="target === 'chat' ? !chatPreferencesReady : !playerAvailable">
      <div role="group" :aria-label="t('Font size')">
        <button v-for="[size,label] in sizes" :key="size" :aria-pressed="style.size === size"
          @click="updateFont(target,{size})">{{ label }}</button>
      </div>
      <button v-for="[key,label,icon] in styles" :key="key" :aria-label="label" :title="label" :aria-pressed="style[key]"
        @click="updateFont(target,{[key]:!style[key]})"><component :is="icon" :size="16"/></button>
      <div class="preview" :class="fontClass" :style="{ fontFamily }">{{ t('Watching the stream together today! Hello 123') }}</div>
    </fieldset>
    <p v-if="current?.author">{{ t('Font by {a}', { a:current.author }) }}</p>
    <p role="status">{{ feedback || fontStatus }}</p>
  </div>
</template>

<style scoped>
.font-bar, .tabs, .chips, .footer, .choice, .breadcrumb, .breadcrumb button, .search { display:flex; align-items:center; gap:6px; }
.breadcrumb { margin-bottom:12px; }
.breadcrumb button { background:none; border:0; padding-left:0; }
.preferences .font-bar { display:flex; flex-wrap:wrap; padding:10px; margin:0; }
.font-bar [role=group] { display:flex; gap:3px; }
.search { padding:7px 10px; border:1px solid var(--border); border-radius:7px; margin-bottom:9px; color:var(--muted); background:var(--input); }
.search input { flex:1; min-width:0; font-size:13px; border:none; padding:0; color:var(--text); outline:none; }
.search:focus-within { outline:1px solid var(--accent); }
.font-bar > button, .favorite { display:grid; place-items:center; height:30px; width:30px; flex:none; padding:0; }
#font-list { padding:4px; border:1px solid var(--border); border-radius:9px; background:var(--settings-group-surface); }
.tabs, .chips { flex-wrap:wrap; }
.tabs { margin-bottom:8px; }
.tabs button, .chips button, .choice button { background:none; border:0; }
.panel .tabs button, .panel .chips button, .panel .favorite, .font-bar button { color:var(--muted); }
.tabs select { margin-left:auto; font:inherit; font-size:12px; color:var(--text); background:var(--input); border:1px solid var(--border); padding:4px; border-radius:5px; max-width:100%; }
.panel .chips button { border-radius:16px; padding:3px 9px; font-size:12px; border:1px solid var(--border); }
.panel button[aria-pressed=true], .font-bar button[aria-pressed=true] { color:var(--accent); background:var(--font-selected-surface); }
.panel .favorite[aria-pressed=true] { background:none; }
.favorite[aria-pressed=true] :deep(svg) { fill:currentColor; }
#font-list { margin:10px 0 6px; max-height:clamp(150px,36vh,380px); overflow:auto; overscroll-behavior:contain; }
.choice { border-radius:6px; }
.highlight, .panel button:hover { background:var(--control-hover); }
.panel [role=option] { color:var(--text); display:grid; align-items:center; grid-template-columns:1fr 1fr; gap:8px; text-align:left; flex:1; min-width:0; min-height:50px; }
.description { display:grid; min-width:0; }
.description span, .sample { white-space:nowrap; text-overflow:ellipsis; overflow:hidden; }
.description small, .footer small { color:var(--muted); font-size:11px; }
[aria-selected=true] .description span { color:var(--accent); }
.sample { font-size:17px; }
.footer { justify-content:space-between; padding-left:8px; }

.preview { margin-left:auto; }
</style>
