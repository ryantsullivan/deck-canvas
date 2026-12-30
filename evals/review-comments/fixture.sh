#!/bin/bash
set -e
here="$(dirname "$0")"
mkdir -p decks
cp -R "$here/../fixtures/claims.deck" decks/claims.deck
cp "$here/comments.json" decks/claims.deck/comments.json
