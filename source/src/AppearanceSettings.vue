<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { ChevronRight, Bold, Italic } from 'pulsoicon-vue'
import { t } from './i18n'
import { chatPreferencesReady, savePreferences, useChatPreferences, useTypography } from './chatPreferences'
import { findFont, loadCatalog, sizes, typography, type Target } from './appearance'
import ThemePicker from './ThemePicker.vue'
import FontPage from './FontPage.vue'
import WindowOpacitySlider from './WindowOpacitySlider.vue'
import { useWindowOpacity } from './useWindowOpacity'

const { available, percent, ready, failed, request } = useWindowOpacity()

const props = defineProps<{ searchChat:boolean; query:string }>()
const emit = defineEmits<{ navigate:[] }>()
const target = ref<Target>(props.searchChat ? 'chat' : 'system')
const editing = ref(false)
const status = ref('')
const { preferences, messageColor, nicknameColor, fontFamily, fontClass } = useChatPreferences()
const style = computed(() => typography(target.value))
const summary = useTypography(style)
const title = computed(() => target.value === 'system' ? t('Interface font') : t('Chat font'))
function navigate(value:boolean) {
  editing.value = value
  emit('navigate')
}
watch(() => props.query, () => {
  if (props.query) target.value = props.searchChat ? 'chat' : 'system'
  editing.value = false
})
onMounted(() => loadCatalog().catch(() => {
  status.value = t('Could not read the font list. System and offline fonts are still available.')
}))
</script>

<template>
  <div class="appearance">
    <FontPage v-if="editing" :target="target" @back="navigate(false)"/>
    <template v-else>
      <div class="appearance-tabs">
        <button :aria-pressed="target === 'system'" @click="target='system'">{{ t('System') }}</button>
        <button :aria-pressed="target === 'chat'" @click="target='chat'">{{ t('Chat') }}</button>
      </div>
      <template v-if="target === 'system' && available">
        <h2>{{ t('Window transparency') }}</h2>
        <WindowOpacitySlider :label="t('Main window transparency')" :caption="t('Main window')" :percent="percent"
          :ready="ready" :failed="failed" @change="request" @retry="request(null)"/>
      </template>
      <fieldset v-if="target === 'chat'" class="chat-preferences" :disabled="!chatPreferencesReady">
        <div class="row">{{ t('Twitch name colors') }}<input type="checkbox" :aria-label="t('Twitch name colors')" v-model="preferences.twitch" @change="savePreferences"></div>
        <div class="row">{{ t('Show timestamps in chat') }}<input type="checkbox" :aria-label="t('Show timestamps in chat')" v-model="preferences.timestamps" @change="savePreferences"></div>
      </fieldset>
      <ThemePicker :key="target" :chat="target === 'chat'"/>
      <h2>{{ title }}</h2>
      <button class="font-summary" :aria-label="title" @click="navigate(true)">
        <span>{{ findFont(style.font)?.name ?? style.font }}</span>
        <small>· {{ sizes.find(([size]) => size === style.size)?.[1] }}</small>
        <Bold v-if="style.bold" :size="14"/><Italic v-if="style.italic" :size="14"/>
        <span :class="summary.fontClass.value" :style="{fontFamily:summary.fontFamily.value}">{{ t('Aa Preview') }}</span>
        <ChevronRight :size="15"/>
      </button>
      <template v-if="target === 'chat'">
        <h2>{{ t('Preview') }}</h2>
        <div class="chat-preview" :class="fontClass" :style="{color:messageColor,fontFamily,'--name-color':preferences.twitch ? 'var(--accent)' : nicknameColor}">
          <div><strong>River</strong> {{ t('Good evening, everyone!') }}</div>
          <div class="highlighted"><strong>Robin</strong> {{ t('That was amazing!') }}</div>
          <div class="mentioned"><strong>Sage</strong> {{ t('@You Glad you made it!') }}</div>
        </div>
      </template>
    </template>
    <p v-if="status" role="status">{{ status }}</p>
  </div>
</template>

<style>
.preferences .appearance h2 { margin:14px 0 6px; font-size:13px; }
.appearance-tabs { display:inline-flex; background:var(--sidebar); padding:3px; border-radius:8px; }
.preferences .appearance-tabs button { border:1px solid transparent; background:none; color:var(--muted); padding:5px 16px; }
.preferences .appearance-tabs [aria-pressed=true] { border-color:var(--border); background:var(--surface); color:var(--text); }
.preferences .appearance .chat-preferences { margin:12px 0 8px; padding:0 12px; background:var(--surface); }
.preferences .appearance .chat-preferences :is(.row,label) { min-height:39px; padding:5px 0; font-size:13px; }
.appearance input[type=color] { width:26px; height:26px; padding:0; cursor:pointer; border:1px solid var(--border); border-radius:6px; overflow:hidden; }
.appearance input[type=color]::-webkit-color-swatch-wrapper { padding:0; }
.appearance input[type=color]::-webkit-color-swatch { border:0; }
.preferences .font-summary, .chat-preview { width:100%; border:1px solid var(--settings-group-border); background:var(--surface); border-radius:9px; padding:9px 12px; }
.preferences .options .font-summary { display:flex; align-items:center; gap:7px; color:var(--text); }
.font-summary small { color:var(--muted); white-space:nowrap; }
.font-summary span { overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
.font-summary span:last-of-type { margin-left:auto; color:var(--muted); }
.chat-preview > div { padding:4px 8px; border-radius:4px; }
.chat-preview strong { color:var(--name-color); }
.chat-preview .highlighted { background:var(--chat-highlight-surface, var(--highlight-surface)); border-left:3px solid var(--chat-highlight-border, var(--highlight-border)); margin:4px 0; }
.chat-preview .mentioned { background:var(--chat-mention-surface, var(--mention-surface)); border-left:3px solid var(--chat-mention-accent, var(--mention-accent)); }
</style>
