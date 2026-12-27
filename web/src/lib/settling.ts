import { onBeforeUnmount, type Ref, ref } from 'vue'

const SETTLE_MS = 400

/**
 * True for the first moment a card shows, while it's to ignore presses: the second half of a double
 * press on what was there before mustn't decide something nobody has read *(agent)*.
 */
export function useSettling(): Ref<boolean> {
  const settling = ref(true)
  const timer = globalThis.setTimeout(() => (settling.value = false), SETTLE_MS)
  onBeforeUnmount(() => {
    globalThis.clearTimeout(timer)
  })
  return settling
}
