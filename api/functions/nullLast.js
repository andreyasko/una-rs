// In a oneOf, `{type: "null"}` appears at most once and only as the last
// member, so every nullable in the document reads the same way.
export default function nullLast(members) {
  if (!Array.isArray(members)) return;
  const isNull = (m) => m && typeof m === "object" && m.type === "null";
  const at = members.map((m, i) => (isNull(m) ? i : -1)).filter((i) => i >= 0);
  if (at.length === 0) return;
  if (at.length > 1) return [{ message: "`{type: \"null\"}` appears more than once in this oneOf." }];
  if (at[0] !== members.length - 1) return [{ message: "`{type: \"null\"}` must be the last member of the oneOf." }];
  if (members.length === 1) return [{ message: "A oneOf of only `{type: \"null\"}`." }];
}
