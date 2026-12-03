# Device Model & Profiles

Every device is described by `profile.yaml` compiled to `profile.glp`
(ADR-0022). Hardware facts are never hard-coded — addresses/capabilities
come from the profile (INV-5). `gl profile-lint` enforces L-001…L-020;
`gl passport` renders a human-readable Board Passport.
