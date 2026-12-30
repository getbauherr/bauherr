import { expect, type Page } from '@playwright/test'

export const expectNotFound = async (page: Page, path: string): Promise<void> => {
  await page.goto(path)
  await expect(page.getByText('This page does not exist.'), path).toBeVisible()
}
