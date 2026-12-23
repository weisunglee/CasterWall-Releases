<script setup lang="ts">
import { computed, h, type VNode } from 'vue'

const props = defineProps<{ text:string }>()

function inline(text:string) {
  const parts: (string | VNode)[] = []
  let start = 0
  for (const match of text.matchAll(/\*\*([^*\n]+)\*\*|`([^`\n]+)`/g)) {
    parts.push(text.slice(start,match.index))
    parts.push(match[1] ? h('strong',match[1]) : h('code',match[2]))
    start = match.index + match[0].length
  }
  parts.push(text.slice(start))
  return parts
}

const blocks = computed(() => {
  const result: VNode[] = []
  let list: 'ul' | 'ol' | undefined
  let items: VNode[] = []
  for (const line of props.text.split(/\r?\n/)) {
    const item = line.match(/^\s*([-*+]|\d+\.)\s+(.+)$/)
    if (item) {
      const kind = item[1].endsWith('.') ? 'ol' : 'ul'
      if (kind !== list) {
        list = kind
        items = []
        result.push(h(kind,items))
      }
      items.push(h('li',inline(item[2])))
      continue
    }
    list = undefined
    if (!line.trim()) continue
    const heading = line.match(/^#{1,6}\s+(.+)$/)
    if (heading) result.push(h('h3',inline(heading[1])))
    else if (line.startsWith('> ')) result.push(h('blockquote',inline(line.slice(2))))
    else result.push(h('p',inline(line)))
  }
  return result
})
const Content = () => blocks.value
</script>

<template>
  <section class="notes" tabindex="0" aria-labelledby="notes-heading"><Content/></section>
</template>

<style scoped>
.notes { max-height:min(46vh,440px); overflow:auto; overscroll-behavior:contain; scrollbar-width:thin; scrollbar-color:var(--panel-scrollbar) transparent; padding:16px 20px; background:var(--panel-detail-surface); border:1px solid var(--border); border-radius:9px; font-size:14px; line-height:1.6; color:var(--panel-detail-text); }
.notes :deep(h3) { color:var(--accent); font-size:15px; margin:18px 0 8px; }
.notes :deep(p) { color:inherit; margin:8px 0; }
.notes :deep(ul), .notes :deep(ol) { margin:0; padding-inline-start:20px; }
.notes :deep(li) { padding-inline-start:3px; }
.notes :deep(li + li) { margin-top:8px; }
.notes :deep(li::marker) { color:var(--accent); }
.notes :deep(strong) { color:var(--release-strong-text); font-weight:650; }
.notes :deep(code) { background:var(--release-code-surface); border-radius:4px; padding:1px 5px; font-size:.92em; }
.notes :deep(blockquote) { border-inline-start:3px solid var(--accent); margin:14px 0; padding:7px 12px; background:var(--release-quote-surface); }
.notes :deep(> :first-child) { margin-top:0; }
.notes :deep(> :last-child) { margin-bottom:0; }
</style>
