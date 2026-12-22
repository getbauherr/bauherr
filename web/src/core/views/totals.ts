export type Totals = {
  shippedLast7Days: number
  finishedLast7Days: number
  medianSecondsToAccept: number | null
  firstPassAcceptRate: number | null
  exceptionRate: number | null
  sentBackFromVerifyLast7Days: number
  sentBackFromShipLast7Days: number
}
