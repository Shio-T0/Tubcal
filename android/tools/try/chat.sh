#!/usr/bin/env bash
# chat.sh: a Matrix server of our own on 127.0.0.1:8008 with three people on it (mira, tomas, lena; passwords test-<name>)
S=$PWD; mkdir -p "$S/synapse"; I=matrixdotorg/synapse:latest
if [ ! -f "$S/synapse/homeserver.yaml" ]; then
  docker run --rm -v "$S/synapse:/data" -e SYNAPSE_SERVER_NAME=localhost -e SYNAPSE_REPORT_STATS=no $I generate 2>&1 | tail -1
  docker run --rm -v "$S/synapse:/data" --entrypoint sh $I -c 'cat >> /data/homeserver.yaml <<E

enable_registration: true
enable_registration_without_verification: true
rc_message: {per_second: 1000, burst_count: 1000}
rc_registration: {per_second: 1000, burst_count: 1000}
rc_login: {address: {per_second: 1000, burst_count: 1000}, account: {per_second: 1000, burst_count: 1000}, failed_attempts: {per_second: 1000, burst_count: 1000}}
rc_invites: {per_room: {per_second: 1000, burst_count: 1000}, per_user: {per_second: 1000, burst_count: 1000}, per_issuer: {per_second: 1000, burst_count: 1000}}
rc_joins: {local: {per_second: 1000, burst_count: 1000}, remote: {per_second: 1000, burst_count: 1000}}
serve_server_wellknown: false
allow_public_rooms_over_federation: false
federation_domain_whitelist: []
trusted_key_servers: []
experimental_features: {msc4186_enabled: true}
E'
fi
docker run -d --rm --name tubcal-syn -p 127.0.0.1:8008:8008 -v "$S/synapse:/data" $I >/dev/null
for i in $(seq 20); do curl -sf http://127.0.0.1:8008/_matrix/client/versions >/dev/null && break; sleep 1; done
for u in mira tomas lena; do docker exec tubcal-syn register_new_matrix_user -c /data/homeserver.yaml -u $u -p "test-$u" --no-admin http://localhost:8008 2>&1 | tail -1; done
