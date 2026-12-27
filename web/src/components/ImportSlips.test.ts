import { enableAutoUnmount, mount, RouterLinkStub } from '@vue/test-utils'
import { afterEach, expect, it } from 'vitest'
import ImportSlips from './ImportSlips.vue'

enableAutoUnmount(afterEach)

const open = () =>
  mount(ImportSlips, {
    props: { words: '3 likely slips across 2 payees' },
    global: { stubs: { RouterLink: RouterLinkStub } },
    attachTo: document.body,
  })

it('says what was found, and Review fixes opens the re-check', () => {
  const slips = open()
  expect(slips.get('p').text()).toBe('3 likely slips across 2 payees')
  const link = slips.getComponent(RouterLinkStub)
  expect(link.text()).toBe('Review fixes')
  expect(link.props('to')).toBe('/history-recheck')
})

it('Later puts the buttons away and says where to find them', async () => {
  const slips = open()
  await slips.get('button').trigger('click')
  expect(slips.find('button').exists()).toBe(false)
  expect(slips.findComponent(RouterLinkStub).exists()).toBe(false)
  const line = slips.get('p')
  expect(line.text()).toBe(
    '3 likely slips across 2 payees. Re-check history has them when you’re ready.',
  )
  expect(document.activeElement).toBe(line.element)
})
