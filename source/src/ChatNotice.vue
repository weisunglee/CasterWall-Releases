<script setup lang="ts">
import { computed } from 'vue'
import { Flame } from 'pulsoicon-vue/icons/flame'
import { Coins } from 'pulsoicon-vue/icons/coins'
import { Megaphone } from 'pulsoicon-vue/icons/megaphone'
import { t } from './i18n'
import { chatAuthor } from './chatAuthor'
import ChatBadge from './ChatBadge.vue'
import ChatRedemption, { type Reward } from './ChatRedemption.vue'
import ChatSource from './ChatSource.vue'
import ChatBody from './ChatBody.vue'
import DeletedBody from './DeletedBody.vue'
import type { Line, Media } from './ChatLine.vue'

export interface Notice {
  reward?:Reward; kind:string; anonymous?:boolean; color?:string; tier?:number; prime?:boolean; months?:number
  recipient?:string; total?:number; cumulative?:number; batch?:string; streak?:number; points?:number; system?:string
}
const props = defineProps<{ login:string; clipActor?:string; line:Pick<Line,'deleted'|'author'|'author_login'|'badges'|'text'|'source'|'subscription'>; notice:Notice; pointsIcon?:string; badges?:Record<string,string>; nickname:string; parts:Media[] }>()
const notice = computed(()=>props.notice)
const author = computed(() => props.line.author || props.line.author_login ? chatAuthor(props.line.author, props.line.author_login) : '')
const announcement = computed(()=>notice.value.kind === 'announcement')
const watchStreak = computed(() => notice.value.kind === 'watch_streak')
const points = computed(() => watchStreak.value && (notice.value.points ?? 0) > 0 ? notice.value.points : undefined)
const summary = computed(()=>{
  const n = notice.value
  const details:string[] = []
  switch (n.kind) {
    case 'announcement': return ''
    case 'sub': details.push(t('Subscribed')); break
    case 'resub': details.push(t('Resubscribed')); break
    case 'sub_gift':
      details.push(n.recipient ? t('Gifted a subscription to {name}',{name:n.recipient}) : t('Gifted a subscription'))
      if (n.batch) details.push(t('Community gift'))
      break
    case 'community_sub_gift':
      details.push(n.total === 1 ? t('Gifted one subscription to the community') : n.total ? t('Gifted {count} subscriptions to the community',{count:n.total}) : t('Gifted subscriptions to the community'))
      break
    case 'watch_streak':
      return n.streak === 1 ? t('Watched 1 stream!') : n.streak
        ? t('Watched {count} consecutive streams!',{count:n.streak}) : t('Shared a watch streak')
    default: {
      if (n.system) return n.system
      switch (n.kind) {
        case 'gift_paid_upgrade': return t('Continued a gifted subscription')
        case 'prime_paid_upgrade': return t('Upgraded a Prime subscription')
        case 'raid': return t('Started a raid')
        case 'unraid': return t('Canceled a raid')
        case 'pay_it_forward': return t('Paid a gift forward')
        case 'bits_badge_tier': return t('Earned a Bits badge')
        case 'charity_donation': return t('Donated to charity')
        case 'modiversary': return t('Moderator anniversary')
        case 'gifted_drops_summary': return t('Gifted Drops')
        case 'ritual': return t('Community ritual')
        case 'rewardgift': return t('Gifted a reward')
        case 'extendsub': return t('Extended a subscription')
        default: return t('Chat notification')
      }
    }
  }
  if (n.prime) details.push('Prime')
  else if (n.tier) details.push(t('Tier {tier}',{tier:n.tier}))
  if (n.months) {
    if (n.kind === 'sub_gift') details.push(n.months === 1 ? t('1-month gift') : t('{months}-month gift',{months:n.months}))
    else details.push(n.months === 1 ? t('1 month') : t('{months} months',{months:n.months}))
  }
  if (!n.anonymous && n.cumulative) details.push(t('{count} gifted in this channel',{count:n.cumulative}))
  return details.join(' · ')
})
</script>

<template>
  <div class="chat-notice" :class="{announcement}" :data-color="notice.color">
    <template v-if="notice.reward">
      <slot/>
      <ChatRedemption :author="line.author?.trim() || line.author_login" :reward="notice.reward" :icon="pointsIcon"/>
    </template>
    <div v-if="announcement" class="notice-title"><Megaphone :size="16" aria-hidden="true"/>{{ t('Announcement') }}</div>
    <div v-if="!notice.reward" class="notice-header" :class="{'streak-header':watchStreak}">
      <slot/>
      <Flame v-if="watchStreak" class="streak-icon" :size="16" aria-hidden="true"/>
      <ChatSource v-if="line.source" :source="line.source"/>
      <template v-if="!notice.system || watchStreak">
        <strong v-if="notice.anonymous">{{ t('Anonymous') }}</strong>
        <template v-else>
          <ChatBadge v-for="key in line.badges" :key="key" :badge="key" :image="badges?.[key]" :subscription="line.subscription" :fallback="!badges"/>
          <strong v-if="author" :style="{color:nickname}">{{ author }}</strong>
        </template>
      </template>
      <span v-if="points" class="streak-points" role="img" :aria-label="t('+{points} channel points',{points})">
        <span>+</span><Coins :size="14" aria-hidden="true"/><span class="streak-points-count">{{ points }}</span>
      </span>
      <span v-if="!watchStreak && summary" class="notice-summary">{{ summary }}</span>
    </div>
    <strong v-if="watchStreak" class="streak-highlight">{{ summary }}</strong>
    <span v-if="line.text && !notice.anonymous" :class="{'notice-body':!announcement}">
      <template v-if="announcement && author">: </template>
      <DeletedBody v-if="line.deleted" :text="line.text"/>
      <ChatBody v-else :parts="parts" :login="login" :clip-actor="clipActor"/>
    </span>
    <slot name="tail"/>
  </div>
</template>

<style scoped>
.chat-notice { --notice:var(--notice-accent); margin:4px 0; border-inline-start:3px solid var(--notice); background:var(--notice-surface); padding:6px 9px !important; line-height:1.55; white-space:pre-wrap; overflow-wrap:anywhere; }
.announcement { --notice:var(--announcement-gold); border-inline-end:3px solid var(--notice); }
.announcement[data-color="blue"] { --notice:var(--announcement-blue); }
.announcement[data-color="green"] { --notice:var(--announcement-green); }
.announcement[data-color="purple"] { --notice:var(--announcement-purple); }
.announcement[data-color="orange"] { --notice:var(--announcement-orange); }
.notice-title { color:var(--notice); font-weight:700; display:flex; align-items:center; gap:6px; margin-bottom:3px; font-size:.93em; }
.notice-header { display:inline; }
.streak-header { display:flex; align-items:center; flex-wrap:wrap; gap:4px; }
.streak-header :deep(:is(.chat-badge, .badge-text)) { margin-inline-end:0; }
.streak-icon { flex:none; color:var(--notice); }
.streak-points { display:inline-flex; flex:none; align-items:center; border-radius:4px; padding:0 4px; background:var(--notice-badge-surface); color:var(--notice); font-size:.88em; font-variant-numeric:tabular-nums; }
.streak-points-count { margin-inline-start:3px; }
.streak-highlight { display:block; margin-top:2px; }
strong + .notice-summary { margin-inline-start:.45em; }
.notice-body { display:block; margin-top:2px; }
</style>
