// In a oneOf, `{type: "null"}` appears at most once, only as the last
// member, and only beside a `$ref`: a schema with a type says it can be
// null with `type: [<type>, "null"]` (docs/api-clients.md, finding S1).
// Run on the unresolved document, so a `$ref` is still a `$ref`.
export default (members) => {
  if (!Array.isArray(members)) return;
  const isNull = (m) => m && typeof m === "object" && m.type === "null";
  const at = members.flatMap((m, i) => (isNull(m) ? [i] : []));
  if (at.length === 0) return;
  if (at.length > 1) return [{ message: "`{type: \"null\"}` appears more than once in this oneOf." }];
  if (at[0] !== members.length - 1) return [{ message: "`{type: \"null\"}` must be the last member of the oneOf." }];
  if (members.length === 1) return [{ message: "A oneOf of only `{type: \"null\"}`." }];
  if (members.length === 2 && typeof members[0]?.type === "string") {
    return [{ message: "A nullable schema with a type is written `type: [<type>, \"null\"]`, not as a oneOf." }];
  }
};
