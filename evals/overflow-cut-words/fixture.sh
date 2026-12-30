#!/bin/bash
set -e
here="$(dirname "$0")"
mkdir -p decks
cp -R "$here/../fixtures/claims.deck" decks/claims.deck
cp "$here/s-plan.html" decks/claims.deck/slides/s-plan.html
