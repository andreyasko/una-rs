-- The pages every site has, as UNA installs them: About, Terms of Service
-- and Privacy Policy, each a text block with UNA's starting text (the terms
-- and policy are templates for the operator to finish). `{site_title}` in
-- a text block is replaced by the site's name when the page is resolved.
-- They're linked from a new footer menu.
--
-- System pages can be edited but not deleted, and keep their path: links,
-- menus and clients point at them.

ALTER TABLE pages ADD COLUMN system boolean NOT NULL DEFAULT false;

UPDATE pages SET system = true WHERE id = 1 AND uri = '/';

INSERT INTO pages (id, uri, layout, title_key, visible_to, system) VALUES
    (60, '/about', 'single', 'page.about', NULL, true),
    (61, '/terms', 'single', 'page.terms', NULL, true),
    (62, '/privacy', 'single', 'page.privacy', NULL, true)
ON CONFLICT (uri) DO NOTHING;

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT b.id, b.page_id, 'main', 0, 'layout.text', jsonb_build_object('body_html', b.body), NULL
FROM (VALUES
    (200, 60, $body$<p>Welcome! This is a community for people who want to meet others with similar interests, share what they know and keep in touch.</p>
<p>Members set up a profile, post news, photos and links, comment on each other's posts and follow the people and topics they care about. Anyone can look around. To post, comment or message other members, sign up for an account.</p>
<p>To keep this a good place for everyone, we ask members to:</p>
<ul>
<li>be respectful, especially when they disagree;</li>
<li>share only what they have the right to share;</li>
<li>keep other people's private information private;</li>
<li>report anything that breaks these rules, so moderators can deal with it.</li>
</ul>
<p>The full rules are in our <a href="/terms">Terms of Service</a>, and our <a href="/privacy">Privacy Policy</a> explains how we handle your data.</p>
<p>This site is <a href="https://unacms.com">powered by UNA CMS platform</a>, open-source software for building online communities and social networks.</p>$body$),
    (201, 61, $body$<p><em>Note for the site operator: this is a starting template, not legal advice. Fill in the parts in square brackets, adapt the rest to your site and to the laws that apply to you, have a lawyer review it where needed, and then delete this note.</em></p>
<h3>About these terms</h3>
<p>These terms apply to everyone who visits or uses {site_title} (the "site"). By using the site or signing up for an account, you agree to them. If you do not agree, please do not use the site.</p>
<h3>Who runs this site</h3>
<p>{site_title} is run by [the name of the person or organisation that runs the site] ("we", "us"), its operator. We set these terms, decide how they apply and enforce them.</p>
<p>The site is built with UNA, open-source community software made by UNA, Inc. UNA, Inc. does not run this site, is not a party to these terms and has no control over them, over what is posted here or over how we enforce them. Send questions and complaints about the site to us, not to UNA, Inc.</p>
<h3>Your account</h3>
<ul>
<li>You must be at least [minimum age] years old to sign up.</li>
<li>Give accurate information when you sign up and keep it up to date.</li>
<li>Keep your password safe. You are responsible for what happens in your account, so tell us straight away if you think someone else has used it.</li>
<li>Do not create an account for someone else without their permission.</li>
</ul>
<h3>Your content</h3>
<p>You keep the rights to what you post. By posting it, you let us store it, show it to the audience you choose and make the copies that running the site needs. This permission ends when you delete the content or your account, apart from copies that other members have already shared and copies we must keep for a limited time, such as backups.</p>
<p>You are responsible for what you post. Post only what you have the right to share.</p>
<h3>Rules</h3>
<p>When you use the site, do not:</p>
<ul>
<li>break the law, or help or encourage others to break it;</li>
<li>harass, threaten or bully anyone, or attack people for who they are;</li>
<li>share other people's private information without their consent;</li>
<li>post content that infringes someone else's copyright, trademark or other rights;</li>
<li>post anything that sexualises or exploits children;</li>
<li>send spam, run scams or pretend to be someone else;</li>
<li>upload malware, try to get into accounts or areas you are not allowed to use, collect other members' data without their consent, or disrupt the site.</li>
</ul>
<p>[Add any rules that are specific to your community.]</p>
<h3>Moderation</h3>
<p>We may review, hide or remove content, and limit, suspend or close accounts that break these terms or put the site or other people at risk. Where we can, we will tell you what we did and why. To report content or a member, use the Report option on the site or contact us.</p>
<h3>Paid features</h3>
<p>If the site offers paid memberships or other paid features, the price, what you get and how to cancel are shown before you pay. [Add your payment, renewal, cancellation and refund terms, or delete this section if the site has nothing paid.]</p>
<h3>Other people's content and other sites</h3>
<p>Content posted by members belongs to them and does not necessarily reflect our views. Links to other websites are provided for convenience. We are not responsible for those websites.</p>
<h3>Closing your account</h3>
<p>You can stop using the site at any time and delete your account in your account settings. We may close an account as described under Moderation.</p>
<h3>No warranty and limits of liability</h3>
<p>We provide the site "as is" and "as available". We work to keep it running and safe, but we cannot promise that it will always be available, free of errors or secure. As far as the law allows, we are not liable for indirect losses or for losses caused by other members' content or actions. Nothing in these terms takes away rights that the law gives you and that cannot be waived.</p>
<h3>Changes to these terms</h3>
<p>We may update these terms. The current version is always on this page, with the date it was last changed. If a change is significant, we will tell members before it takes effect, for example on the site or by email. If you keep using the site after a change takes effect, you accept the updated terms.</p>
<h3>Applicable law</h3>
<p>[State which country's or state's law governs these terms and where disputes are settled.]</p>
<h3>Contact</h3>
<p>For questions about these terms, contact us at [an email address, a postal address or a link to your contact page].</p>
<p>Last updated: [date].</p>$body$),
    (202, 62, $body$<p><em>Note for the site operator: this is a starting template, not legal advice. List what your site actually collects and the services you actually use, fill in the parts in square brackets, have a lawyer check it against the laws that apply to you, and then delete this note.</em></p>
<h3>Who is responsible for your data</h3>
<p>{site_title} (the "site") is run by [the name of the person or organisation that runs the site] ("we", "us"), its operator. We decide what personal data the site collects, why and for how long, and we are responsible for it. Some laws call this role the data controller.</p>
<p>The site is built with UNA, open-source community software made by UNA, Inc. UNA, Inc. does not run this site. Collecting, using and storing personal data here is entirely at our discretion and under our control, not UNA, Inc.'s. Send questions and requests about your data to us.</p>
<h3>What we collect</h3>
<ul>
<li><strong>Account details:</strong> your email address and password, and a phone number if you add one. We do not store your password in readable form.</li>
<li><strong>Profile and content:</strong> your profile details and pictures, and what you post, comment, react to, follow or join. Who can see each item depends on the privacy settings you choose.</li>
<li><strong>Messages:</strong> private messages are stored on the site's servers so they can be delivered.</li>
<li><strong>Usage and device data:</strong> the pages you open and the actions you take, with the time, your IP address, browser, device type and language. Our servers also keep logs of requests and errors.</li>
<li><strong>Cookies and local storage:</strong> a cookie keeps you signed in, and others remember settings such as language and theme. If you use our mobile app and allow notifications, we keep a device token to send them. [List any analytics, advertising or other third-party services you add, and the cookies they set.]</li>
<li><strong>Payments:</strong> if you buy something on the site, a payment provider handles the payment. We get a confirmation, not your full card details. [Delete this item if the site has nothing paid.]</li>
<li><strong>From other people:</strong> other members may mention you, tag you or invite you by email.</li>
</ul>
<h3>Why we use it</h3>
<ul>
<li>to run your account and show your content to the audience you chose;</li>
<li>to send you emails and notifications about your account and activity, which you can turn off in your settings, except for essential ones such as password resets;</li>
<li>to send you news about the site, only if you agreed to receive it;</li>
<li>to keep the site safe: to stop spam, abuse and fraud and to handle reports;</li>
<li>to understand how the site is used and improve it;</li>
<li>to meet our legal obligations.</li>
</ul>
<p>Where the law requires a legal basis for using personal data, we rely on our agreement with you (the Terms of Service), our legitimate interest in running a safe and useful site, your consent (which you can withdraw at any time), and our legal obligations. [Check which of these apply to you under your laws.]</p>
<h3>Who can see it</h3>
<ul>
<li><strong>Other members and visitors</strong> see your profile and posts as your privacy settings allow.</li>
<li><strong>Service providers</strong> that help us run the site, such as hosting, storage, email delivery and payment providers, process data for us and only to provide their service. [List them.]</li>
<li><strong>Authorities</strong> get data when the law requires it, or when it is needed to protect someone's rights or safety.</li>
<li><strong>A new operator</strong> gets the data if the site is transferred to someone else, and this policy continues to apply.</li>
</ul>
<p>We do not sell your personal data. [If you share data for advertising or other purposes, describe that here instead.]</p>
<p>Our servers and service providers may be in countries other than yours. [Say where they are and how data sent there is protected.]</p>
<h3>How long we keep it</h3>
<p>We keep your account data and content for as long as your account exists. When you delete your account, we delete your profile and delete or anonymise your content within [period], apart from what the law requires us to keep. Copies in backups are deleted within [period]. Server logs are kept for [period].</p>
<h3>Your rights</h3>
<ul>
<li><strong>Access and copy:</strong> you can ask us what data we hold about you and for a copy of it.</li>
<li><strong>Correction:</strong> you can correct most of your data yourself in your profile and account settings, or ask us to.</li>
<li><strong>Deletion:</strong> you can delete your content, or your whole account in your account settings.</li>
<li><strong>Objection and consent:</strong> you can object to some uses of your data and withdraw any consent you gave, for example by unsubscribing from emails.</li>
</ul>
<p>To use these rights, contact us. We may need to confirm your identity first. Depending on where you live, you may also be able to complain to your data protection authority.</p>
<h3>Security</h3>
<p>We take reasonable steps to protect your data, such as limiting who can access it. No system is completely secure, so we cannot guarantee it. Use a strong password that you do not use anywhere else. If a breach affects your data, we will tell you where the law requires us to.</p>
<h3>Children</h3>
<p>The site is not meant for children under [minimum age]. We do not knowingly collect their data. If you believe a child has given us personal data, contact us and we will delete it.</p>
<h3>Changes to this policy</h3>
<p>We may update this policy. The current version is always on this page, with the date it was last changed. If a change is significant, we will tell members before it takes effect, for example on the site or by email.</p>
<h3>Contact</h3>
<p>For questions or requests about your data, contact us at [an email address, a postal address or a link to your contact page]. [Add your data protection officer or representative, if you have one.]</p>
<p>Last updated: [date].</p>$body$)
) AS b (id, page_id, body)
WHERE EXISTS (SELECT 1 FROM pages p WHERE p.id = b.page_id);

INSERT INTO menus (name) VALUES ('footer') ON CONFLICT DO NOTHING;

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to) VALUES
    (200, 'footer', 0, 'About', 'menu.about', 'info', '{"type": "route", "path": "/about"}', NULL),
    (201, 'footer', 1, 'Terms', 'menu.terms', 'file-text', '{"type": "route", "path": "/terms"}', NULL),
    (202, 'footer', 2, 'Privacy', 'menu.privacy', 'shield', '{"type": "route", "path": "/privacy"}', NULL);
