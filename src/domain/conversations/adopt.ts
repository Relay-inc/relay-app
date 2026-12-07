/** The project a conversation that lost its saved record goes back to: the one its first message named, when the
 *  vault still has it (by key, or by the name it shows under); else null, a general conversation. */
export function adoptedProject(named: string | undefined, projects: { name: string; label?: string }[]): string | null {
  if (!named) return null;
  return (projects.find(p => p.name === named) ?? projects.find(p => p.label === named))?.name ?? null;
}
