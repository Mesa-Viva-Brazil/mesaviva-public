# Mesa Viva · Comece aqui

Guia para colocar o Mesa Viva no ar **no seu próprio servidor na nuvem**, sem depender de nenhum computador ligado em casa.

---

## 1. A ideia em uma frase

O Mesa Viva roda na **Cloudflare** (uma rede de servidores no mundo todo, com pontos em São Paulo, Rio, Fortaleza, Porto Alegre e outras cidades do Brasil). Seu computador só é usado **uma vez**, para instalar e publicar. Depois disso o cardápio, o painel do dono, a tela do garçom e a da cozinha ficam no ar 24 horas, mesmo com seu computador desligado.

```
Cliente escaneia o QR ──► Cloudflare (servidor perto do Brasil) ──► banco de dados D1
                                 ▲
Seu computador ── só para publicar novas versões (comando: sh deploy/cf/deploy.sh)
```

Nada de VPS, nada de servidor para atualizar, nada de "o computador desligou e o site caiu".

---

## 2. Quanto custa (valores de nov/2026)

| Item | Plano | Preço | Para quê |
|---|---|---|---|
| Cloudflare Workers | **Free** | R$ 0 | Testar e mostrar demos. Limite: 100 mil acessos/dia e 5 milhões de leituras de banco/dia. |
| Cloudflare Workers | **Paid** (recomendado quando tiver restaurante de verdade) | **US$ 5/mês ≈ R$ 30/mês** (dólar ~R$ 5,50 + IOF 3,5%) | Sem risco de o site parar no meio do jantar por limite diário. |
| Domínio `.com.br` | Registro.br | **R$ 40/ano** | Ex.: `mesaviva.com.br`. Pode registrar com CPF. |
| Certificado HTTPS, proteção contra ataques (DDoS), CDN | incluídos | R$ 0 | — |
| **Total quando estiver vendendo** | | **≈ R$ 400 por ano** | Atende dezenas de restaurantes. |

Confira o dólar do dia no seu banco: a Cloudflare cobra em dólar no cartão.
Cartão: qualquer cartão de crédito com compra internacional (Nubank, Inter, C6, Wise etc.).

### O que vem no plano Paid (US$ 5/mês)

| Recurso | Incluído por mês | Uso real do Mesa Viva |
|---|---|---|
| Requisições (acessos) | 10 milhões | um restaurante médio usa ~100 mil |
| Tempo de processamento | 30 milhões de ms | ~10 ms por página |
| Banco D1, leituras | 25 bilhões de linhas | um painel de 28 dias lê ~3.300 linhas |
| Banco D1, escritas | 50 milhões de linhas | — |
| Armazenamento do banco | 5 GB | o demo inteiro tem poucos MB |
| Backup automático (Time Travel) | volta o banco a qualquer minuto dos últimos 30 dias | — |
| Memória por requisição | 128 MB | — |

### Especificações técnicas

- **Aplicativo:** Rust compilado para WebAssembly, rodando em Cloudflare Workers.
- **Banco de dados:** Cloudflare D1 (SQLite gerenciado), até 10 GB por banco.
- **Arquivos (fotos, modelos 3D, vídeos):** servidos direto pela CDN da Cloudflare.
- **Região do banco:** a Cloudflare ainda não tem banco D1 na América do Sul. Use `enam` (leste da América do Norte), a mais próxima: ~120 ms do Brasil, imperceptível para o cliente. As páginas do cardápio ficam em cache nos servidores brasileiros.
- **LGPD:** o cardápio não pede nome, telefone nem login do cliente. Só guarda um número aleatório por visita. Os únicos dados pessoais são os logins da equipe (usuário + senha criptografada).

### Por que não um servidor brasileiro tradicional (VPS)?

Magalu Cloud, Locaweb, Hostinger, KingHost e AWS São Paulo funcionam, mas: o código foi feito para Cloudflare Workers e teria que ser adaptado; uma VPS precisa de atualizações de segurança, backups e monitoramento manuais; e costuma custar mais que US$ 5/mês. **Recomendação: Cloudflare.** Use serviços brasileiros só para o domínio (Registro.br).

---

## 3. Antes de começar (15 min)

1. **Conta no GitHub:** https://github.com/signup
2. **Conta na Cloudflare:** https://dash.cloudflare.com/sign-up
3. **Ligue a verificação em duas etapas (2FA)** nas duas contas, com um app autenticador (Google Authenticator, Authy, 1Password). Isso é o mais importante para a segurança.
4. **Computador** Mac, Linux ou Windows. No Windows, abra o PowerShell como administrador, rode `wsl --install`, reinicie e use o terminal "Ubuntu" para todo o resto.

---

## 4. Instalação, passo a passo (uma vez só, ~40 min)

Copie e cole cada comando no Terminal.

### Passo 1 · Ferramentas

```bash
# Node.js 22 (Mac: brew install node@22 · Ubuntu/WSL: veja https://nodejs.org)
node --version          # tem que mostrar v20 ou mais novo

# Rust
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
rustup target add wasm32-unknown-unknown
cargo install worker-build --version 0.9.0 --locked
```

### Passo 2 · Baixar o código

```bash
git clone https://github.com/Mesa-Viva-Brazil/mesaviva-public.git mesaviva
cd mesaviva
```

Dica: depois crie um repositório **privado** seu no GitHub e envie esta pasta para lá. É onde você vai guardar as suas mudanças e dados dos clientes.

### Passo 3 · Entrar na Cloudflare

```bash
npx wrangler login
```
Abre o navegador; clique em **Allow**.

### Passo 4 · Criar o banco de dados

```bash
npx wrangler d1 create mesaviva --location enam
```
O comando mostra um `database_id` (ex.: `1a2b3c4d-...`). Abra o arquivo `wrangler.toml` e troque `COLE-AQUI-O-ID-DO-SEU-D1` por esse id.

### Passo 5 · Criar a chave secreta das mesas

Essa chave assina os QR codes das mesas, para ninguém conseguir fazer pedido falso.

```bash
openssl rand -base64 32 | npx wrangler secret put MV_TABLE_KEY
```
Se perguntar se quer criar o Worker "mesaviva", responda **Y**.
A chave fica guardada só na Cloudflare. **Não anote em arquivo, não mande por WhatsApp.** Trocar a chave invalida todos os QR impressos.

### Passo 6 · Publicar

```bash
sh deploy/cf/deploy.sh
```
No final aparece o endereço, algo como **`https://mesaviva.SEU-NOME.workers.dev`**. O site já está no ar, com o restaurante de demonstração **Casa Oliva**.

### Passo 7 · Criar o seu login

```bash
./build.sh                                     # compila as ferramentas (alguns minutos)
./bin/mesaviva-admin user set victor           # cria o usuário; digite uma senha forte (não aparece na tela)
./bin/mesaviva-admin user super victor on      # você vira administrador geral
```
Abra o endereço do Passo 6 e entre com esse usuário.

**Pronto: o Mesa Viva está no seu servidor.** 🎉

---

## 5. Seu próprio domínio (opcional, ~30 min + até 24 h de propagação)

1. Registre o domínio em https://registro.br (R$ 40/ano).
2. Na Cloudflare: **Add a site** → digite o domínio → plano **Free**. Ela mostra dois "nameservers".
3. No Registro.br: **Editar DNS / Alterar servidores DNS** → cole os dois nameservers da Cloudflare.
4. Quando a Cloudflare disser que o site está **Active**, edite o `wrangler.toml`:
   ```toml
   routes = [{ pattern = "cardapio.seudominio.com.br", custom_domain = true }]
   ```
   e na seção `[vars]`:
   ```toml
   MV_PUBLIC_ORIGIN = "https://cardapio.seudominio.com.br"
   ```
5. Publique de novo: `sh deploy/cf/deploy.sh`
6. Imprima os QR das mesas de novo em `/admin/<restaurante>/qr`.

---

## 6. Passar para o plano Paid (quando tiver o primeiro cliente)

Cloudflare → **Workers & Pages** → **Plans** → **Workers Paid** (US$ 5/mês).
Depois: **Billing → Notifications** e crie um aviso de gastos, para receber e-mail se algum dia passar do esperado.

---

## 7. Segurança · checklist curto

- [ ] 2FA ligado no GitHub, na Cloudflare e no Registro.br.
- [ ] Senhas fortes e diferentes para cada pessoa (dono, garçom, cozinha). Crie um login por pessoa:
      `./bin/mesaviva-admin user set joao` e `./bin/mesaviva-admin user grant joao <restaurante> staff`
- [ ] Nunca colocar senhas ou chaves em arquivos do repositório. O arquivo `.dev.vars` (uso local) já está no `.gitignore`.
- [ ] Enquanto não lançar, deixe `MV_PRIVATE = "1"` no `wrangler.toml` (o site inteiro pede login). Para abrir o cardápio ao público, mude para `"0"` e publique.
- [ ] Alguém saiu da equipe? `./bin/mesaviva-admin user delete <nome>`. Suspeita de senha vazada? `./bin/mesaviva-admin user logout-all`.
- [ ] Backup mensal extra (além do automático):
      `npx wrangler d1 export mesaviva --remote --output backup-$(date +%F).sql`
      Guarde fora do repositório (ex.: Google Drive).

---

## 8. Comandos do dia a dia

| Quero... | Comando |
|---|---|
| Publicar uma mudança | `sh deploy/cf/deploy.sh` |
| Ver o que está acontecendo no servidor | `npx wrangler tail mesaviva` |
| Listar usuários / ver tentativas de login | `./bin/mesaviva-admin user list` · `./bin/mesaviva-admin user log` |
| Dar acesso de dono a um restaurante | `./bin/mesaviva-admin user grant <nome> <restaurante> owner` |
| Logo do restaurante no QR | `./bin/mesaviva-admin restaurant logo <restaurante> logo.svg` |
| Testar no seu computador antes de publicar | `npx wrangler d1 migrations apply mesaviva --local` e depois `npx wrangler dev` → http://127.0.0.1:8787 (crie `.dev.vars` com `MV_DEV=1` e `MV_TABLE_KEY=` + uma chave qualquer longa) |

## 9. Deu problema?

| Sintoma | Solução |
|---|---|
| `MV_TABLE_KEY is not set` | Faça o Passo 5. |
| `database_id` inválido | Confira se colou o id do Passo 4 no `wrangler.toml`. |
| `worker-build: command not found` | `source "$HOME/.cargo/env"` e repita o Passo 1. |
| Cliente não consegue pedir nem chamar o garçom | O QR foi impresso antes de trocar a chave ou o domínio: imprima de novo. |
| Site fora do ar no plano Free | Estourou o limite diário; volta à meia-noite UTC (21h em Brasília). Solução definitiva: plano Paid. |

Detalhes técnicos de cada tela e das funções: veja o [README.md](README.md). Apresentação do produto: [docs/apresentacao.md](docs/apresentacao.md).
