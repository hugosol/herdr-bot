import { screen, waitFor, within } from '@testing-library/react'
import type { UserEvent } from '@testing-library/user-event'
import { expect } from 'vitest'

export async function pickLaunchOption(user: UserEvent, picker: HTMLElement, value: string) {
  await waitFor(() => expect(picker).toBeEnabled())
  await user.click(picker)
  const list = within(await screen.findByRole('listbox'))
  const option = list.getAllByRole('option').find(item => item.dataset.value === value)
  if (!option) throw new Error(`未找到发起选项：${value}`)
  await user.click(option)
}

export async function showLaunchOptions(user: UserEvent) {
  const dialog = within(screen.getByTestId('chat-creation-dialog'))
  const summary = await dialog.findByLabelText('发起选项', { selector: 'summary' })
  if (!summary.closest('details')!.open) await user.click(summary)
}
