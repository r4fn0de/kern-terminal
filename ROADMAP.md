# Kern — Roadmap

Propostas para o terminal no macOS, em ordem sugerida de implementação.
Os atalhos e as estimativas são sugestões, não compromissos de entrega.

## Prioridades

### 1. Histórico inteligente de comandos

Encontrar e reutilizar comandos sem procurar manualmente na saída do terminal.
Partir das sugestões do histórico do shell e dos [Command Blocks](docs/features/command-blocks.md).

- [x] Abrir uma busca por correspondência aproximada (fuzzy) com `⌘⇧H`.
- [x] Mostrar comandos recentes sem duplicatas e alternar entre todos os diretórios e o diretório atual.
- [x] Filtrar por sucesso ou erro quando o código de saída estiver disponível. Não inferir diretório ou resultado de registros que não tenham esses dados.
- [x] Usar `Tab` para visualizar a saída da execução selecionada, se ela ainda estiver no scrollback.
- [x] Usar `Enter` para inserir o comando no prompt sem executá-lo, `⌘C` para copiar e `Esc` para fechar.

### 2. Integração nativa com Git

- [x] Mostrar no cabeçalho de cada pane a branch, o número de arquivos modificados e os commits à frente ou atrás da referência remota.
- [x] Identificar worktrees para distinguir agentes que trabalham no mesmo repositório.
- [x] Oferecer ações para copiar o nome da branch e abrir o repositório.
- [x] Atualizar os dados sem bloquear o terminal e ocultá-los fora de repositórios Git.

### 3. Arrastar e soltar abas e panes

- [x] Reordenar abas na barra horizontal e na sidebar por arraste. Impacto alto, esforço médio.
- [x] Mover panes entre posições do layout sem reiniciar seus processos. Impacto alto, esforço alto.

### 4. Quick Terminal

- [ ] Mostrar ou ocultar um terminal flutuante com um atalho global configurável, mesmo em outro aplicativo.
- [ ] Abrir no monitor ativo, com entrada e saída animadas pelo topo da tela e suporte a movimento reduzido.
- [ ] Permitir ajustar altura, posição e transparência.
- [ ] Manter a sessão independente e os processos em execução enquanto a janela estiver oculta.

### 5. Agent Center

- [x] Reunir em uma visão os agentes de todas as abas, com projeto, pane, estado, progresso e mensagem quando disponíveis.
- [x] Exibir apenas estados informados pelo programa via [OSC 7501](docs/reference/escape-sequences.md), sem deduzir atividade pelo volume de saída.
- [x] Abrir o pane de um agente e oferecer um atalho para ir ao próximo que precisa de atenção.
- [x] Distinguir pedidos de permissão, perguntas, autenticação, erros e conclusões nas notificações.

### 6. Workspaces por projeto

- [x] Salvar e nomear vários ambientes de desenvolvimento, além da [restauração automática](docs/features/session-restore.md) da última sessão.
- [x] Guardar diretórios, abas, divisões, proporções, pane ativo e programas configurados por workspace.
- [x] Reabrir um ambiente pelo nome, respeitando as regras de confiança para [retomar programas](docs/features/program-resume.md).

### 7. Sessões persistentes (attach/detach)

- [x] Desconectar a interface sem encerrar os processos da sessão.
- [x] Listar sessões disponíveis e reconectar à mesma sessão, em vez de abrir um shell novo no diretório salvo.
- [x] Reconectar automaticamente ao abrir o Kern às sessões vivas destacadas.
- [x] Ressuscitar sessões shell após quit, crash ou reboot com host supervisionado (LaunchAgent no macOS).

Impacto muito alto, esforço alto. Diferente dos workspaces, a persistência mantém os processos vivos, não apenas o layout.

## Outras melhorias

| Funcionalidade | Impacto | Esforço | Status |
| --- | --- | --- | --- |
| Histórico da área de transferência | Alto | Médio |
| Busca global entre abas e panes | Alto | Médio |
| Modo de cópia com navegação estilo Vim | Alto | Médio |
| Pré-visualização de arquivos e imagens com Quick Look | Alto | Médio |
| Links para abrir arquivos no editor na linha e coluna indicadas | Alto | Baixo | ✅ |
| Perfis personalizados de terminal | Alto | Médio |
| Importação de temas do Ghostty | Médio | Baixo |
| Monitoramento de CPU e memória por pane | Médio | Médio | ✅ |
| Confirmação antes de colar comandos com várias linhas | Alto | Baixo |
