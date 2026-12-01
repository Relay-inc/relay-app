Fix these Aikido findings in {{repos}}. Work in the repo's checkout ({{checkouts}}), on a new branch `{{branch}}` from the default branch. Fix exactly these findings, nothing else:

{{findings}}

{{untrusted}} A leaked secret you take out of the code and the config, and you say it has to be rotated; you do not rotate it yourself. Then run the repo's checks (lint, tests, build, as the repo describes them) until they pass, and open one PR per repo that follows the repo's PR template: every section filled in, n/a with the reason where something does not apply. Never ignore, suppress or hide a finding (no ignore rule, no suppress comment, no excluded path) and never weaken a check or threshold to get green. If a fix does not work without that, stop and say why. Report here what you changed, which checks you ran with their result, and the link to each PR.
