import type { DecisionAction } from '../components/ticket/DecisionForm'
import { NOTE_PROMPTS, NOTE_SAYS } from './ticket-words'

export const BACK_ACTION: DecisionAction = {
  choice: 'back-to-brief',
  variant: 'outline',
  label: 'Back to Brief',
  prompt: NOTE_PROMPTS['working/back-to-brief'] ?? '',
  say: NOTE_SAYS['working/back-to-brief'] ?? '',
}
