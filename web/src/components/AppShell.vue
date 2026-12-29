<script setup lang="ts">
// Phone: header + bottom tab bar. From `lg`: sidebar (docs/spec/foundations.md#frontend).
import { computed } from 'vue'
import { useRoute } from 'vue-router'
import { useReviewCount } from '@/api/review'
import { useUndecided } from '@/api/undecided'
import AppLogo from '@/components/AppLogo.vue'
import CountBadge from '@/components/CountBadge.vue'
import LogOutButton from '@/components/LogOutButton.vue'
import PausedBanner from '@/components/PausedBanner.vue'
import ServerBanner from '@/components/ServerBanner.vue'
import SyncStatus from '@/components/SyncStatus.vue'
import { sidebarSections, tabs } from '@/lib/nav'
import { cn } from '@/lib/utils'
import { useAppearance } from '@/theme/appearance'

const route = useRoute()
const title = computed(() => route.meta.title)
const undecided = useUndecided()
const waiting = useReviewCount()
// The login's palette and mode, once its profile loads.
useAppearance()
const sidebar = computed(() => sidebarSections((undecided.data.value?.length ?? 0) > 0))
</script>

<template>
  <div class="min-h-dvh lg:flex">
    <nav
      aria-label="Sidebar"
      class="sticky top-0 hidden h-dvh w-60 shrink-0 flex-col gap-1 border-r bg-muted/40 p-3 lg:flex"
    >
      <AppLogo class="px-2 py-3 text-lg" />
      <!-- Scrolls when a short window can't hold every screen. -->
      <div class="flex min-h-0 flex-col gap-1 overflow-y-auto">
        <div
          v-for="(section, index) in sidebar"
          :key="index"
          :role="section.heading ? 'group' : undefined"
          :aria-label="section.heading"
          class="flex flex-col gap-1"
          :class="index > 0 && 'border-t pt-1'"
        >
          <p
            v-if="section.heading"
            aria-hidden="true"
            class="px-2 pt-1 text-xs font-medium text-muted-foreground"
          >
            {{ section.heading }}
          </p>
          <RouterLink
            v-for="item in section.items"
            :key="item.to"
            v-slot="{ href, navigate, isActive }"
            :to="item.to"
            custom
          >
            <a
              :href="href"
              :aria-current="isActive ? 'page' : undefined"
              :class="
                cn(
                  'flex shrink-0 items-center gap-2 rounded-md px-2 py-1.5  hover:bg-accent',
                  isActive && 'bg-accent font-medium',
                )
              "
              @click="navigate"
            >
              <component :is="item.icon" class="size-4" aria-hidden="true" />
              {{ item.label }}
              <CountBadge
                v-if="item.to === '/review'"
                :count="waiting.data.value ?? 0"
                class="ml-auto"
              />
            </a>
          </RouterLink>
        </div>
      </div>
      <!-- The sync status sits above Log out, which sits at the foot: the sidebar has no More *(agent)*. -->
      <SyncStatus variant="button" class="mt-auto hover:bg-accent" />
      <LogOutButton class="rounded-md px-2 py-1.5 hover:bg-accent" />
    </nav>

    <div class="flex min-w-0 flex-1 flex-col">
      <header
        class="sticky top-0 z-30 flex h-12 items-center border-b bg-background px-4 lg:static lg:h-auto lg:border-none lg:px-6 lg:pt-6"
      >
        <!-- The phone has no sidebar, so its header carries the logo, then the screen's title *(agent)*. -->
        <AppLogo class="lg:hidden" />
        <span class="mx-3 h-5 border-l lg:hidden" aria-hidden="true" />
        <h1 class="truncate font-semibold lg:text-xl">{{ title }}</h1>
        <SyncStatus variant="pill" class="ml-auto" />
      </header>

      <ServerBanner />
      <PausedBanner />

      <main class="flex-1 pb-20 lg:pb-10">
        <slot />
      </main>

      <nav
        aria-label="Tabs"
        class="fixed inset-x-0 bottom-0 z-40 grid h-16 grid-cols-5 border-t bg-background pb-[env(safe-area-inset-bottom)] lg:hidden"
      >
        <RouterLink
          v-for="item in tabs"
          :key="item.to"
          v-slot="{ href, navigate }"
          :to="item.to"
          custom
        >
          <a
            :href="href"
            :aria-current="route.meta.tab === item.tab ? 'page' : undefined"
            :class="
              cn(
                'flex flex-col items-center justify-center gap-0.5 text-xs text-muted-foreground',
                route.meta.tab === item.tab && 'font-medium text-foreground',
              )
            "
            @click="navigate"
          >
            <span class="relative">
              <component :is="item.icon" class="size-5" aria-hidden="true" />
              <CountBadge
                v-if="item.tab === 'review'"
                :count="waiting.data.value ?? 0"
                class="absolute -top-1.5 left-3"
              />
            </span>
            {{ item.label }}
          </a>
        </RouterLink>
      </nav>
    </div>
  </div>
</template>
