#!/bin/sh
# Export the last N days of Casa Oliva demo activity (sessions, events, orders) from the Mac
# database to SQL for D1. Keeps the import under the free plan's 100k rows written per day.
#   deploy/cf/export-demo-data.sh data/mesaviva.db 28 > /tmp/demo.sql
set -e
DB="${1:-data/mesaviva.db}"; DAYS="${2:-28}"
SINCE=$(( ($(date +%s) - DAYS*86400) * 1000 ))
# name the columns: later migrations add columns, so bare VALUES(...) would stop matching
q() { sqlite3 "$DB" -cmd ".mode insert $1" "$2" | sed "s/^INSERT INTO $1 VALUES/INSERT INTO $1($3) VALUES/"; }
echo "DELETE FROM events WHERE session_id IN (SELECT id FROM sessions WHERE restaurant_id=1);"
echo "DELETE FROM sessions WHERE restaurant_id=1;"
echo "DELETE FROM order_lines WHERE order_id IN (SELECT id FROM orders WHERE restaurant_id=1);"
echo "DELETE FROM orders WHERE restaurant_id=1;"
q sessions "SELECT id,restaurant_id,table_no,started_at,arm,tier,load_ms FROM sessions WHERE restaurant_id=1 AND started_at>=$SINCE" id,restaurant_id,table_no,started_at,arm,tier,load_ms
q events "SELECT e.id,e.session_id,e.ts,e.ts_server,e.kind,e.dish_id,e.value FROM events e JOIN sessions s ON s.id=e.session_id WHERE s.restaurant_id=1 AND s.started_at>=$SINCE" id,session_id,ts,ts_server,kind,dish_id,value
q orders "SELECT id,restaurant_id,session_id,table_no,source,ts,status FROM orders WHERE restaurant_id=1 AND ts>=$SINCE" id,restaurant_id,session_id,table_no,source,ts,status
q order_lines "SELECT l.order_id,l.dish_id,l.item_name,l.qty,l.price_cents FROM order_lines l JOIN orders o ON o.id=l.order_id WHERE o.restaurant_id=1 AND o.ts>=$SINCE" order_id,dish_id,item_name,qty,price_cents
