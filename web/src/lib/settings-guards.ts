export const ticketsMessage = (tickets: number): string =>
  `This Product has ${tickets} ${tickets === 1 ? 'ticket' : 'tickets'} and cannot be deleted.`
