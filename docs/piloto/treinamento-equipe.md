# Mesa Viva: treinamento da equipe (piloto)

Guia de 15 minutos para cozinha e garçons antes do turno piloto. Imprima e deixe perto do tablet.

## Antes do turno (gerente)
- [ ] Tablet da cozinha e celular/tablet dos garçons carregados e no Wi-Fi do restaurante
- [ ] Cada pessoa entrou com o **próprio usuário** (nunca um login compartilhado)
- [ ] Cozinha aberta em `/staff/<restaurante>/cozinha`, garçons em `/staff/<restaurante>/garcom`
- [ ] Cartões de QR impressos em todas as mesas (`/admin/<restaurante>/qr`); teste 2 mesas com o celular
- [ ] Pratos esgotados marcados em "Esgotados de hoje"
- [ ] Papel e caneta à mão como plano B

## Cozinha
1. Um pedido novo aparece sozinho na tela (não precisa atualizar).
2. Ao começar, toque **Começar preparo**.
3. Quando sair, toque **Marcar pronto**: o garçom recebe o aviso na hora.
4. Acabou um ingrediente? Marque o prato como **Esgotado**; o cardápio dos clientes para de oferecer.

## Garçom
1. **Chamado de mesa**: toque **Marcar visto** → **Estou indo** → **Marcar atendido**. O cliente vê cada passo no celular.
2. **Pedido pronto**: busque na cozinha e toque **Marcar entregue**.
3. **Cliente pediu de boca** (modo C): em **Lançar pedido da mesa**, escolha a mesa e os pratos e toque **Lançar**. Vai direto para a cozinha.
4. Atrasos aparecem em destaque ("Atenção", "Atrasado"): atenda esses primeiro.

## Se aparecer a barra vermelha "Sem conexão"
- A tela pode estar desatualizada. Verifique o Wi-Fi do aparelho.
- A tela volta sozinha quando a internet voltar; não precisa recarregar.
- Se passar de 2 minutos: anote os pedidos no papel e avise o gerente.

## O que o cliente vê
- Escaneia o QR da mesa, vê os pratos em 3D e pode pedir ou chamar o garçom pelo celular.
- Quem preferir pedir ao garçom continua pedindo normalmente (lance no tablet).

## Depois do turno (gerente)
- [ ] Exporte o relatório do caixa e importe em `/admin/<restaurante>/vendas` (modo B)
- [ ] Confira o fechamento do dia: caixa × Mesa Viva
- [ ] Anote o que travou, o que confundiu e o que a equipe pediu (vira issue no GitHub)
- [ ] Pergunte ao dono: "Quer continuar usando?" (critério de sucesso do piloto)
