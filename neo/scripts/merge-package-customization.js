// Merges customization configs (package.next.js, package.expo.js) into apps' package.json
const fs = require('fs');
const path = require('path');

const root = path.resolve(__dirname, '..');
const configPath = path.join(root, 'packages/app/customization/config');

const nextCustom = require(path.join(configPath, 'package.next.js'));
const expoCustom = require(path.join(configPath, 'package.expo.js'));

const merge = (base, custom) => ({
  ...base,
  dependencies: { ...base.dependencies, ...(custom?.dependencies || {}) },
});

// Writes an app's package.json only when the customization adds something to
// it, keeping the file's final newline: with nothing to merge, an install
// leaves the committed file as it is.
const write = (relativePath, custom) => {
  const file = path.join(root, relativePath);
  const text = fs.readFileSync(file, 'utf8');
  const base = JSON.parse(text);
  const merged = merge(base, custom);
  if (JSON.stringify(merged) === JSON.stringify(base)) return;
  fs.writeFileSync(file, JSON.stringify(merged, null, 2) + (text.endsWith('\n') ? '\n' : ''));
};

write('apps/next/package.json', nextCustom);
write('apps/expo/package.json', expoCustom);
