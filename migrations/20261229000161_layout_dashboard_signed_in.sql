-- The dashboard is for everyone signed in: also for an account whose email
-- isn't confirmed yet, a profile waiting for approval, a suspended one and
-- an account with no profile, none of which hold the member role. As the
-- members' home it is what `/` shows, and those landed on the guests' page
-- instead. What it counts is the viewer's own, which `GET /me/dashboard`
-- already answers them. A page whose audience a site changed stays as it is.
UPDATE pages
SET visible_to = '{member,account,unconfirmed,pending,suspended}'
WHERE id = 73 AND uri = '/dashboard' AND visible_to = '{member}';
