<script setup lang="ts">
import EditAction from './EditAction.vue'
import { t } from './i18n'
import { computed, onMounted, ref, watch } from 'vue'
import { MessageSquare } from 'pulsoicon-vue/icons/message-square'
import { X } from 'pulsoicon-vue/icons/x'
import ChatBody from './ChatBody.vue'
import ChatLine, { type Line } from './ChatLine.vue'
import { chatParts, replyParts, type ProfileRoom } from './chatParts'

const props = defineProps<{ login:string; room:ProfileRoom; target?:Line; parentLine?:Line; known:Map<string,string>; nickname:(line:Line)=>string; busy:boolean }>()
defineEmits<{ cancel:[] }>()
const root = computed(() => props.target?.reply?.thread_message_id ?? props.target?.id)
const lines = computed(() => props.target ? props.room.lines.filter(line => line.id === root.value || line.reply?.thread_message_id === root.value || line.id === props.target?.reply?.parent_message_id) : [])
const parent = computed(() => props.target?.reply)
const missingParent = computed(() => parent.value && !lines.value.some(line => line.id === parent.value?.parent_message_id) ? parent.value : undefined)
const missingParts = computed(() => missingParent.value ? replyParts(missingParent.value.parent_message_body, props.parentLine, props.room.catalog, props.known) : [])
const panel = ref<HTMLElement>()
function showTarget() {
  panel.value?.querySelector('.chosen')?.scrollIntoView({block:'nearest'})
}
onMounted(showTarget)
watch(() => props.target?.id, showTarget, {flush:'post'})
</script>

<template>
  <section :aria-label="t('Thread')" class="reply-thread">
    <div><MessageSquare :size="16"/><strong>{{ t('Thread') }}</strong><button :disabled="busy" :aria-label="t('Close thread')" @click="$emit('cancel')"><X :size="16"/></button></div>
    <article ref="panel" v-if="target">
      <template v-if="parent">
        <small v-if="parent.thread_message_id !== parent.parent_message_id && !lines.some(line => line.id === root)">{{ t('Thread started by @{a}', { a: parent.thread_user_name }) }}</small>
        <div v-if="missingParent"><strong>{{ missingParent.parent_user_name }}</strong>：<ChatBody :parts="missingParts"/></div>
      </template>
      <ChatLine v-for="line in lines" :key="line.id" :class="{nested:line.id !== root,chosen:target.id === line.id}" :line="line" :login="login"
        :nickname="nickname(line)" :badges="room.badges" :parts="chatParts(line, room.catalog, undefined, room.cheermotes)"/>
    </article>
    <div><strong>{{ target ? t('Replying to @{a}', { a: target.author }) : t('The original message can no longer be replied to') }}</strong> · <EditAction :disabled="busy" @click="$emit('cancel')"/></div>
  </section>
</template>

<style scoped>
section { min-height:0; overflow:auto; overflow-wrap:anywhere; border-top:1px solid var(--border); }
section > div { display:flex; align-items:center; gap:6px; padding-top:4px; }
section > div:first-child button { margin-left:auto; }
article { max-height:min(24vh,180px); overflow:auto; line-height:1.5; }
article > div { padding:4px; }
article > small { font-size:inherit; }
.nested { border-left:3px solid var(--border); padding-left:12px; }
.chosen { background:var(--thread-selected-surface); }
button { flex:none; display:flex; color:var(--accent); border:none; background:none; padding:4px; }
</style>
