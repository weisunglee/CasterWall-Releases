<script setup lang="ts">
import { computed } from 'vue'
import { Reply } from 'pulsoicon-vue/icons/reply'
import ChatBody from './ChatBody.vue'
import type { Line } from './ChatLine.vue'
import { replyParts } from './chatParts'
import { t } from './i18n'

const props = defineProps<{
  author: string
  body: string
  parent?: Pick<Line, 'text' | 'fragments' | 'deleted'>
  catalog?: Record<string, string>
  known?: Map<string, string>
}>()
const parts = computed(() => replyParts(props.body, props.parent, props.catalog, props.known))
const label = computed(() => t('Reply to @{a} · {b}', { a: props.author, b: '\u0000' }).split('\u0000'))
</script>

<template>
  <div class="reply-preview" :title="body">
    <Reply :size="13" aria-hidden="true"/> {{ label[0] }}<ChatBody :parts="parts"/>{{ label[1] }}
  </div>
</template>
