#!/bin/bash
set -e
here="$(dirname "$0")"
mkdir -p decks
cp -R "$here/../fixtures/claims.deck" decks/claims.deck
sed -i "s/1,900 hours a quarter by Q4/2,100 hours a quarter by Q4/" decks/claims.deck/slides/s-ask.html
