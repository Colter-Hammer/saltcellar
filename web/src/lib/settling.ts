import { onBeforeUnmount, type Ref, ref } from 'vue'

const SETTLE_MS = 400

/**
 * `settling` is true for a moment after each `settle()`, when what's on the screen has just moved
 * and is to ignore presses: the second half of a double press on what was there before mustn't
 * decide something nobody has read *(agent)*.
 */
export function useSettle(): { settling: Ref<boolean>; settle: () => void } {
  const settling = ref(false)
  let timer: ReturnType<typeof globalThis.setTimeout> | undefined
  onBeforeUnmount(() => {
    globalThis.clearTimeout(timer)
  })
  return {
    settling,
    settle() {
      settling.value = true
      globalThis.clearTimeout(timer)
      timer = globalThis.setTimeout(() => (settling.value = false), SETTLE_MS)
    },
  }
}

/** `useSettle`, for the first moment a card shows. */
export function useSettling(): Ref<boolean> {
  const { settling, settle } = useSettle()
  settle()
  return settling
}
