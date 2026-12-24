# Security

## Supported versions

una-rs is before 1.0 and has one line of releases. A fix is made on `main` and comes out with the next release; releases already tagged are not patched. To have every fix, run the latest release or a later commit of `main`.

## Reporting a vulnerability

Report it privately on GitHub: the repository's **Security** tab, then **Report a vulnerability**. Only the maintainers see the report, and the discussion and the fix happen there. Please don't open a public issue or pull request about it.

If the tab has no such button, open an issue that says only that you have a security report to make, with nothing about what it is.

What helps:

- the version or commit, and how it runs (the image, a build of your own, a site with modules of its own);
- what someone can do that they shouldn't, and what they need first: nothing, an account, a role;
- the steps or requests that show it, on an installation of your own;
- the lines in the code, if you found them.

Try things only on an installation of your own. Don't test on someone else's site, and don't include real people's data in a report.

[UNA](https://github.com/unacms/UNA) itself, the PHP product, is another project. Report what you find in it to that project, privately, the way it asks for.
