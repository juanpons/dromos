#!/bin/bash
# Registers dromos-ci with Gitea, as the user `runner`. It asks for the token without showing it,
# so the token is on no command line. Take the token from the repository dromos (Settings,
# Actions, Runners), so that the runner takes dromos' jobs only.
set -euo pipefail
cd /home/runner/runner
read -rsp "Registration token: " token
echo
GITEA_RUNNER_REGISTRATION_TOKEN="$token" gitea-runner register --no-interactive \
    --instance https://desktop:3000 --name dromos-ci --labels dromos:host --config config.yaml
