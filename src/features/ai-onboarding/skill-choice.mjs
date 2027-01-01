/** Only the active instance can be selected. Older vaults have no instance field. */
export function availableSkills(skills) {
  return skills.filter(skill => !skill.retired && !skill.problem);
}

export function currentChoices(skills, saved) {
  return availableSkills(skills).filter(skill => saved?.[skill.id] === (skill.instance ?? ""));
}

export function skillChange(agent, restricted, chosen) {
  if (!restricted) return { agent, act: "reset-skills" };
  return {
    agent, act: "skills",
    skills: Object.fromEntries(availableSkills(chosen).map(skill => [skill.id, skill.instance ?? ""])),
  };
}
