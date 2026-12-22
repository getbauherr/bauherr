import { z } from 'zod'

const text = (max: number) => z.string().trim().min(1).max(max)

export const questionSchema = z.object({
  field: text(40),
  text: text(200),
  options: z.array(text(80)).min(2).max(4),
  suggested: text(80),
})

export type RequestQuestion = z.infer<typeof questionSchema>
