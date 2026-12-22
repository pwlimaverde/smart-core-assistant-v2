import 'dart:async';

import 'package:dependencies_module/dependencies_module.dart';
import 'package:operacional_module/operacional_module.dart'
    show AvatarDoContato;

import '../../../../shared/permissoes.dart';
import '../../../../shared/exclusao.dart';
import '../../../../shared/vincular_contato_a_cliente.dart';
import '../../../../shared/widgets/tenant_drawer.dart';
import '../../domain/errors/contatos_errors.dart';
import '../../domain/model/agenda.dart';
import '../../domain/model/contato.dart';
import '../../domain/services/agenda_do_celular.dart';
import '../../domain/services/cadastro_de_contato.dart';
import '../../domain/services/juncao_de_contatos.dart';
import '../controllers/contatos_controllers.dart';
import '../widgets/dialogo_contato.dart';
import '../widgets/dialogo_duplicados.dart';
import '../widgets/dialogo_ia_em_lote.dart';
import '../widgets/dialogo_importacoes.dart';
import '../widgets/dialogo_importar_arquivo.dart';
import '../widgets/dialogo_juncoes.dart';
import '../widgets/dialogo_juntar.dart';
import '../widgets/dialogo_lista_branca.dart';
import '../widgets/dialogo_sincronizar_agenda.dart';

/// Contatos do tenant — quem fala com a empresa pelo WhatsApp.
///
/// A v1 tinha esta tela no admin do tenant; sem ela não há como responder
/// "esse número que ligou é cliente nosso?" sem abrir a conversa.
///
/// C4: o cadastro passa a nascer aqui também. Enquanto um contato só existia
/// porque mandou mensagem, o "iniciar atendimento" do C3 não achava ninguém
/// para escolher — e conhecer o cliente por telefone não bastava para
/// registrá-lo.
final class ContatosPage extends StatefulWidget {
  const ContatosPage({super.key});

  @override
  State<ContatosPage> createState() => _ContatosPageState();
}

class _ContatosPageState extends State<ContatosPage> {
  late final ContatosController _controller;
  final _busca = TextEditingController();
  Timer? _debounce;

  /// B3 (plano 44) — a agenda do celular, quando registrada e a sessão pode
  /// importar (`operacional:admin`).
  AgendaDoCelular? _agenda;
  List<ConexaoComAgenda> _conexoes = const [];

  /// F5 (plano 47) — a junção, para `operacional:admin`; `null` = não oferece.
  JuncaoDeContatos? _juncao;

  /// O servidor devolve no máximo estes pares por vez.
  static const _tetoDeDuplicados = 50;

  /// F5c — quantos pares parecem ser a mesma pessoa.
  int _duplicados = 0;

  /// O primeiro contato marcado; a lista espera a escolha do segundo.
  Contato? _marcado;

  @override
  void initState() {
    super.initState();
    _controller = inject<ContatosController>();
    if (GetIt.instance.isRegistered<AgendaDoCelular>() &&
        sessaoPodeAlterar('/tenant/contatos/importar')) {
      _agenda = inject<AgendaDoCelular>();
    }
    _juncao = juncaoDaSessao();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _controller.carregar();
      unawaited(_carregarConexoes());
      unawaited(_contarDuplicados());
    });
  }

  /// B3 — as conexões com o estado da agenda (botão e faixa). Best-effort:
  /// sem elas, a tela segue sem o botão.
  Future<void> _carregarConexoes() async {
    final agenda = _agenda;
    if (agenda == null) return;
    final res = await agenda.conexoes();
    if (!mounted) return;
    if (res case Success(:final value)) {
      setState(() => _conexoes = value.where((c) => c.disponivel).toList());
    }
  }

  /// B3 — "Sincronizar contatos" (gatilho `botao`).
  Future<void> _sincronizarPeloBotao() async {
    final agenda = _agenda;
    if (agenda == null) return;
    final conectadas = _conexoes.where((c) => c.conectada).toList();
    if (conectadas.isEmpty) {
      ScaffoldMessenger.of(context).showSnackBar(
        const SnackBar(
          content: Text(
            'Nenhuma conexão com agenda está conectada agora. Conecte o '
            'WhatsApp na tela Conexões e tente de novo.',
          ),
        ),
      );
      return;
    }
    final aplicou = await abrirSincronizacaoDaAgenda(
      context,
      agenda: agenda,
      conexoes: conectadas,
      gatilho: 'botao',
    );
    if (aplicou) await _controller.carregar();
    await _carregarConexoes();
  }

  /// F5c — sem resposta, a tela segue sem a faixa.
  Future<void> _contarDuplicados() async {
    final res = await _juncao?.sugestoes();
    if (!mounted) return;
    if (res case Success(:final value)) {
      setState(() => _duplicados = value.length);
    }
  }

  Future<void> _revisarDuplicados(JuncaoDeContatos juncao) async {
    final juntou = await abrirDuplicados(context, juncao);
    if (!mounted) return;
    if (juntou) await _controller.carregar();
    await _contarDuplicados();
  }

  /// F5 — primeiro toque marca o contato; o segundo, em outro, abre a prévia.
  Future<void> _marcarParaJuntar(Contato contato) async {
    final juncao = _juncao;
    final marcado = _marcado;
    if (juncao == null) return;
    if (marcado == null || marcado.id == contato.id) {
      setState(() => _marcado = marcado == null ? contato : null);
      return;
    }
    final juntou = await abrirJuncao(
      context,
      juncao,
      contatoA: marcado.id,
      contatoB: contato.id,
    );
    if (!juntou || !mounted) return;
    setState(() => _marcado = null);
    await _controller.carregar();
    await _contarDuplicados();
  }

  /// B3 — a faixa "Sincronização pendente — revisar": faz a pergunta (se
  /// ainda não respondida) ou abre a sincronização do pareamento.
  Future<void> _revisarPendencia(ConexaoComAgenda conexao) async {
    final agenda = _agenda;
    if (agenda == null) return;
    var sincronizar = conexao.sincronizacaoPendente;
    if (conexao.perguntaPendente) {
      final resposta = await perguntarSincronizarAgenda(context);
      if (resposta == null || !mounted) return;
      final res = await agenda.responderPergunta(
        instanceId: conexao.id,
        sincronizar: resposta,
      );
      if (!mounted) return;
      if (res case Failure(:final error)) {
        ScaffoldMessenger.of(context)
            .showSnackBar(SnackBar(content: Text(error.message)));
        return;
      }
      sincronizar = resposta;
    }
    if (sincronizar && mounted) {
      final aplicou = await abrirSincronizacaoDaAgenda(
        context,
        agenda: agenda,
        conexoes: [conexao],
        gatilho: 'pareamento',
        aguardarAgenda: true,
      );
      if (aplicou) await _controller.carregar();
    }
    await _carregarConexoes();
  }

  @override
  void dispose() {
    _debounce?.cancel();
    _busca.dispose();
    super.dispose();
  }

  /// Cada tecla é uma consulta ao banco; sem o atraso, digitar um nome de dez
  /// letras dispararia dez varreduras e a última nem seria a que responde.
  void _aoDigitar(String texto) {
    _debounce?.cancel();
    _debounce = Timer(
      const Duration(milliseconds: 350),
      () => _controller.carregar(busca: texto.trim()),
    );
  }

  @override
  Widget build(BuildContext context) {
    return AppScaffold(
      title: 'Contatos',
      drawer: const TenantDrawer(),
      actions: [
        // B3 (plano 44) — sincronizar com a agenda do celular, para quem
        // administra e tem conexão com agenda.
        if (_agenda != null && _conexoes.isNotEmpty)
          IconButton(
            key: const ValueKey('sincronizar-contatos'),
            icon: const Icon(Icons.sync),
            tooltip: 'Sincronizar contatos. $textoDoLimiteDaAgenda',
            onPressed: _sincronizarPeloBotao,
          ),
        // D2 (plano 44) — importar arquivo .vcf/.csv e o histórico de lotes.
        // Importar contatos de terceiros em massa é do administrador.
        if (sessaoPodeAlterar('/tenant/contatos/importar')) ...[
          IconButton(
            key: const ValueKey('importar-arquivo'),
            icon: const Icon(Icons.upload_file),
            tooltip: 'Importar arquivo (.vcf ou .csv)',
            onPressed: () => abrirImportacaoDeArquivo(context, _controller),
          ),
          IconButton(
            key: const ValueKey('importacoes'),
            icon: const Icon(Icons.history),
            tooltip: 'Importações',
            onPressed: () => abrirImportacoes(context, _controller),
          ),
        ],
        if (_juncao case final juncao?)
          IconButton(
            key: const ValueKey('juncoes'),
            icon: const Icon(Icons.call_merge),
            tooltip: 'Junções',
            onPressed: () async {
              if (await abrirJuncoes(context, juncao)) {
                await _controller.carregar();
              }
            },
          ),
        IconButton(
          icon: const Icon(Icons.refresh),
          tooltip: 'Recarregar',
          onPressed: () => _controller.carregar(),
        ),
        // F6 — ativar/desativar a IA de todos os contatos da busca atual. Sem
        // `clientes:write` não há menu: o servidor recusaria de todo jeito.
        if (sessaoPodeAlterar('/tenant/contatos'))
          PopupMenuButton<bool>(
            key: const ValueKey('menu-ia-em-lote'),
            icon: const Icon(Icons.smart_toy_outlined),
            tooltip: 'IA de todos os contatos',
            onSelected: (habilitado) =>
                abrirIaEmLote(context, _controller, habilitado: habilitado),
            itemBuilder: (_) {
              final daBusca = _controller.busca.isEmpty ? '' : ' desta busca';
              return [
                PopupMenuItem(
                  value: true,
                  child: Text('Ativar IA de todos$daBusca'),
                ),
                PopupMenuItem(
                  value: false,
                  child: Text('Desativar IA de todos$daBusca'),
                ),
              ];
            },
          ),
      ],
      // Sem `clientes:write` não há botão (B2): oferecer e o servidor recusar é
      // a pior forma de dizer que a pessoa só pode consultar.
      floatingActionButton: sessaoPodeAlterar('/tenant/contatos')
          ? FloatingActionButton.extended(
              icon: const Icon(Icons.person_add_alt),
              label: const Text('Novo contato'),
              onPressed: () async {
                final cadastrou = await abrirCadastroDeContato(
                  context,
                  inject<CadastroDeContato>(),
                );
                if (cadastrou) await _controller.carregar();
              },
            )
          : null,
      body: Padding(
        padding: const EdgeInsets.all(AppSpacing.lg),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            // B3 (plano 44) — pendência da agenda depois do pareamento.
            for (final c in _conexoes.where(
              (c) => c.perguntaPendente || c.sincronizacaoPendente,
            )) ...[
              _Faixa(
                key: ValueKey('faixa-agenda-${c.id}'),
                chaveDoBotao: ValueKey('revisar-agenda-${c.id}'),
                icone: Icons.sync_problem,
                texto: c.perguntaPendente
                    ? 'Sincronização pendente — a conexão "${c.nome}" '
                          'pergunta se deseja sincronizar os contatos do '
                          'celular.'
                    : 'Sincronização pendente — revisar os contatos do '
                          'celular da conexão "${c.nome}".',
                aoRevisar: () => _revisarPendencia(c),
              ),
              const SizedBox(height: AppSpacing.md),
            ],
            if (_juncao case final juncao? when _duplicados > 0) ...[
              _Faixa(
                key: const ValueKey('faixa-duplicados'),
                icone: Icons.people_outline,
                texto:
                    'Possíveis duplicados: '
                    '${_duplicados < _tetoDeDuplicados ? _duplicados : '$_tetoDeDuplicados ou mais'}. '
                    'Confira se são a mesma pessoa antes de juntar.',
                aoRevisar: () => _revisarDuplicados(juncao),
              ),
              const SizedBox(height: AppSpacing.md),
            ],
            TextField(
              controller: _busca,
              onChanged: _aoDigitar,
              decoration: const InputDecoration(
                prefixIcon: Icon(Icons.search),
                labelText: 'Buscar por nome, empresa, e-mail ou telefone',
                border: OutlineInputBorder(),
              ),
            ),
            if (_marcado case final marcado?)
              Padding(
                padding: const EdgeInsets.only(top: AppSpacing.md),
                child: Row(
                  key: const ValueKey('faixa-juntar'),
                  children: [
                    const Icon(Icons.merge),
                    const SizedBox(width: AppSpacing.sm),
                    Expanded(
                      child: Text(
                        'Escolha na lista o outro contato para juntar com '
                        '${marcado.exibicao}. Pode buscar à vontade.',
                      ),
                    ),
                    TextButton(
                      onPressed: () => setState(() => _marcado = null),
                      child: const Text('Cancelar'),
                    ),
                  ],
                ),
              ),
            const SizedBox(height: AppSpacing.lg),
            Expanded(
              child: ViewStateBuilder<ContatosController, List<Contato>>(
                controller: _controller,
                onError: (context, error) => AppErrorView(
                  message: error.message,
                  onRetry: () => _controller.carregar(),
                ),
                onSuccess: (context, contatos) {
                  if (contatos.isEmpty) {
                    // Lista vazia por filtro e lista vazia por conta nova são
                    // problemas diferentes; o mesmo texto para os dois mandaria
                    // quem filtrou procurar erro onde não há.
                    return AppEmptyView(
                      title: _controller.busca.isEmpty
                          ? 'Nenhum contato ainda'
                          : 'Nada encontrado',
                      subtitle: _controller.busca.isEmpty
                          ? 'Os contatos aparecem sozinhos quando alguém manda '
                                'mensagem para o seu WhatsApp — e você pode '
                                'cadastrar um agora, antes da primeira '
                                'conversa.'
                          : 'Nenhum contato casa com "${_controller.busca}".',
                    );
                  }

                  final temMais = _controller.temMais;
                  return Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      if (_controller.total > 0) ...[
                        Text(
                          _controller.total == 1
                              ? '1 contato'
                              : '${_controller.total} contatos',
                          key: const ValueKey('total-de-contatos'),
                          style: Theme.of(context).textTheme.bodySmall
                              ?.copyWith(color: context.colors.fgMuted),
                        ),
                        const SizedBox(height: AppSpacing.sm),
                      ],
                      Expanded(
                        child: ListView.separated(
                          itemCount: contatos.length + (temMais ? 1 : 0),
                          separatorBuilder: (_, _) => const SizedBox(height: 8),
                          itemBuilder: (_, i) => i == contatos.length
                              // A chave muda a cada página: o rodapé novo pede
                              // a seguinte assim que aparece.
                              ? _RodapeDaLista(
                                  key: ValueKey('rodape-${contatos.length}'),
                                  controller: _controller,
                                )
                              : _LinhaContato(
                                  item: contatos[i],
                                  controller: _controller,
                                  marcado: _marcado,
                                  aoJuntar: _juncao == null
                                      ? null
                                      : _marcarParaJuntar,
                                ),
                        ),
                      ),
                    ],
                  );
                },
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// F1 (plano 47) — o fim da lista: ao aparecer, pede a página seguinte.
class _RodapeDaLista extends StatefulWidget {
  final ContatosController controller;

  const _RodapeDaLista({super.key, required this.controller});

  @override
  State<_RodapeDaLista> createState() => _RodapeDaListaState();
}

class _RodapeDaListaState extends State<_RodapeDaLista> {
  ContatosError? _erro;

  @override
  void initState() {
    super.initState();
    unawaited(_pedir());
  }

  Future<void> _pedir() async {
    final erro = await widget.controller.carregarMais();
    if (mounted && erro != null) setState(() => _erro = erro);
  }

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.all(AppSpacing.md),
    child: Center(
      child: _erro == null
          ? const SizedBox.square(
              dimension: 24,
              child: CircularProgressIndicator(strokeWidth: 2),
            )
          : TextButton.icon(
              icon: const Icon(Icons.refresh),
              label: const Text(
                'Não foi possível carregar mais. Tentar de novo',
              ),
              onPressed: () {
                setState(() => _erro = null);
                unawaited(_pedir());
              },
            ),
    ),
  );
}

class _LinhaContato extends StatelessWidget {
  final Contato item;
  final ContatosController controller;

  /// F5 — o contato já marcado para juntar.
  final Contato? marcado;

  /// `null` = a sessão não pode juntar.
  final ValueChanged<Contato>? aoJuntar;

  const _LinhaContato({
    required this.item,
    required this.controller,
    this.marcado,
    this.aoJuntar,
  });

  @override
  Widget build(BuildContext context) {
    final muted = context.colors.fgMuted;

    return AppCard(
      padding: const EdgeInsets.all(AppSpacing.md),
      child: Row(
        children: [
          // A foto do contato quando o servidor tem uma; as iniciais, quando
          // não (ou quando a URL não abre) — o mesmo avatar do quadro.
          AvatarDoContato(
            nome: item.exibicao,
            fotoUrl: item.fotoUrl,
            raio: 20,
            // F1 — URL vencida: pede a lista de novo (URLs novas), uma vez.
            aoFalharFoto: controller.recarregarPorFotoQueFalhou,
          ),
          const SizedBox(width: AppSpacing.md),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Flexible(
                      child: Text(
                        item.exibicao,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(fontWeight: FontWeight.bold),
                      ),
                    ),
                    if (!item.ativo) ...[
                      const SizedBox(width: AppSpacing.sm),
                      _Etiqueta(texto: 'Inativo', cor: muted),
                    ] else if (item.semNome) ...[
                      const SizedBox(width: AppSpacing.sm),
                      // Contato sem nome nenhum é o que o operador precisa
                      // completar — marcar evita que ele se perca na lista.
                      _Etiqueta(
                        texto: 'Sem cadastro',
                        cor: context.colors.warning,
                      ),
                    ],
                    // D2 (plano 44) — contato que veio de importação.
                    if (item.origem == 'arquivo' ||
                        item.origem == 'agenda_whatsapp') ...[
                      const SizedBox(width: AppSpacing.sm),
                      _Etiqueta(
                        key: ValueKey('selo-origem-${item.id}'),
                        texto: item.origem == 'arquivo' ? 'Arquivo' : 'Agenda',
                        cor: muted,
                      ),
                    ],
                    // A2 (plano 44) — o sistema ignora este número.
                    // Com vários números, diz se são todos ou alguns (D21).
                    if (item.naListaBranca || item.algunsIgnorados) ...[
                      const SizedBox(width: AppSpacing.sm),
                      _Etiqueta(
                        key: ValueKey('selo-lista-branca-${item.id}'),
                        texto: item.algunsIgnorados
                            ? 'Lista branca: alguns números'
                            : item.numeros.length > 1
                            ? 'Lista branca: todos os números'
                            : 'Lista branca',
                        cor: context.colors.danger,
                      ),
                    ],
                  ],
                ),
                const SizedBox(height: AppSpacing.xs),
                if (item.cargo.isNotEmpty || item.empresa.isNotEmpty)
                  Text(
                    [
                      item.cargo,
                      item.empresa,
                    ].where((p) => p.isNotEmpty).join(' · '),
                    overflow: TextOverflow.ellipsis,
                    style: Theme.of(context).textTheme.bodySmall,
                  ),
                Text(
                  [
                    if (item.telefone.isNotEmpty)
                      item.numeros.length > 1
                          ? '${item.telefone} +${item.numeros.length - 1}'
                          : item.telefone,
                    if (item.email.isNotEmpty) item.email,
                  ].join(' · '),
                  style: Theme.of(context).textTheme.bodySmall
                      ?.copyWith(color: muted),
                ),
              ],
            ),
          ),
          // F1 (plano 47) — só diz que há observação; o texto fica no cadastro.
          if (item.observacoes.isNotEmpty) ...[
            const SizedBox(width: AppSpacing.sm),
            Tooltip(
              message: 'Tem observações',
              child: Icon(
                Icons.sticky_note_2_outlined,
                key: ValueKey('tem-observacao-${item.id}'),
                size: 18,
                color: muted,
              ),
            ),
          ],
          // F4 — a última imagem que o contato mandou, quando há e quem lista
          // pode ver a conversa. Sem imagem (ou URL que não abre), nada.
          if (item.miniaturaUrl.isNotEmpty) ...[
            const SizedBox(width: AppSpacing.md),
            _MiniaturaDaImagem(
              key: ValueKey('miniatura-${item.id}'),
              url: item.miniaturaUrl,
            ),
          ],
          const SizedBox(width: AppSpacing.md),
          Text(
            _quando(item.ultimaInteracao),
            style: Theme.of(context).textTheme.bodySmall
                ?.copyWith(color: muted),
          ),
          const SizedBox(width: AppSpacing.sm),
          _InterruptorDeIa(item: item, controller: controller),
          // A2 (plano 44) — a lista branca é a dos "Números ignorados": só
          // quem administra essa tela (`operacional:admin`) mexe nela.
          if (sessaoPodeAlterar('/tenant/ignorados'))
            IconButton(
              key: ValueKey('lista-branca-${item.id}'),
              icon: Icon(
                item.naListaBranca
                    ? Icons.do_not_disturb_off_outlined
                    : Icons.do_not_disturb_on_outlined,
              ),
              tooltip: item.naListaBranca
                  ? 'Retirar da lista branca'
                  : 'Adicionar à lista branca',
              onPressed: () => abrirListaBranca(context, item, controller),
            ),
          if (aoJuntar case final juntar?)
            IconButton(
              key: ValueKey('juntar-${item.id}'),
              icon: Icon(
                marcado?.id == item.id ? Icons.close : Icons.merge,
                color: marcado == null ? null : context.colors.accent,
              ),
              tooltip: marcado == null
                  ? 'Juntar com outro contato'
                  : marcado!.id == item.id
                  ? 'Desmarcar'
                  : 'Juntar com este',
              onPressed: () => juntar(item),
            ),
          if (!sessaoPodeAlterar('/tenant/contatos'))
            IconButton(
              key: ValueKey('ver-contato-${item.id}'),
              icon: const Icon(Icons.visibility_outlined),
              tooltip: 'Ver cadastro',
              onPressed: () => abrirEdicaoDeContato(
                context,
                item,
                inject<CadastroDeContato>(),
                somenteLeitura: true,
              ),
            )
          else ...[
            // F2 (plano 47) — a empresa do contato, sem abrir o cadastro.
            IconButton(
              key: ValueKey('vincular-cliente-${item.id}'),
              icon: const Icon(Icons.add_business_outlined),
              tooltip: 'Vincular a cliente',
              onPressed: () async {
                if (await vincularContatoACliente(context, item.id)) {
                  await controller.carregar();
                }
              },
            ),
            IconButton(
              icon: const Icon(Icons.edit_outlined),
              tooltip: 'Editar',
              onPressed: () async {
                final mudou = await abrirEdicaoDeContato(
                  context,
                  item,
                  inject<CadastroDeContato>(),
                );
                if (mudou) await controller.carregar();
              },
            ),
            if (item.ativo)
              IconButton(
                icon: const Icon(Icons.visibility_off_outlined),
                tooltip: 'Tirar da lista',
                onPressed: () =>
                    abrirDesativacaoDeContato(context, item, controller),
              )
            else
              IconButton(
                icon: const Icon(Icons.restore_from_trash_outlined),
                tooltip: 'Devolver à lista',
                onPressed: () =>
                    controller.definirAtivo(id: item.id, ativo: true),
              ),
            IconButton(
              icon: const Icon(Icons.delete_forever_outlined),
              tooltip: 'Excluir definitivamente',
              onPressed: () => excluirDefinitivamente(
                context,
                tipo: 'contato',
                id: item.id,
                oQue: 'o contato',
                aoExcluir: controller.carregar,
              ),
            ),
          ],
        ],
      ),
    );
  }
}

/// Um aviso no topo da lista, com o botão "Revisar".
class _Faixa extends StatelessWidget {
  final IconData icone;
  final String texto;
  final Key? chaveDoBotao;
  final VoidCallback aoRevisar;

  const _Faixa({
    super.key,
    required this.icone,
    required this.texto,
    required this.aoRevisar,
    this.chaveDoBotao,
  });

  @override
  Widget build(BuildContext context) {
    final cor = context.colors.warning;
    return Container(
      padding: const EdgeInsets.symmetric(
        horizontal: AppSpacing.md,
        vertical: AppSpacing.sm,
      ),
      decoration: BoxDecoration(
        color: cor.withValues(alpha: 0.10),
        borderRadius: BorderRadius.circular(6),
        border: Border.all(color: cor.withValues(alpha: 0.5)),
      ),
      child: Row(
        children: [
          Icon(icone, color: cor),
          const SizedBox(width: AppSpacing.sm),
          Expanded(child: Text(texto)),
          TextButton(
            key: chaveDoBotao,
            onPressed: aoRevisar,
            child: const Text('Revisar'),
          ),
        ],
      ),
    );
  }
}

/// F4 — miniatura da última imagem do contato na lista.
///
/// A URL é assinada (vale 1 h): quando não abre, some em silêncio — a foto de
/// perfil já pede a recarga da lista, e um ícone de erro no meio da linha não
/// ajuda ninguém. A URL nunca vai para log.
class _MiniaturaDaImagem extends StatelessWidget {
  final String url;

  const _MiniaturaDaImagem({super.key, required this.url});

  @override
  Widget build(BuildContext context) {
    return Tooltip(
      message: 'Última imagem enviada pelo contato',
      child: ClipRRect(
        borderRadius: BorderRadius.circular(6),
        child: Image.network(
          url,
          width: 40,
          height: 40,
          // Decodifica no tamanho da tela, não no da foto.
          cacheWidth: 80,
          cacheHeight: 80,
          fit: BoxFit.cover,
          errorBuilder: (_, _, _) => const SizedBox.shrink(),
        ),
      ),
    );
  }
}

/// F3 — a IA deste contato: interruptor para quem pode alterar o cadastro
/// (`clientes:write`), ícone somente-leitura para quem só consulta.
///
/// Sem diálogo de confirmação: o efeito é de um contato só, está à vista na
/// linha e se desfaz no mesmo clique. Ligar a IA do contato não religa a
/// conversa que um humano assumiu — isso continua sendo feito na ficha.
class _InterruptorDeIa extends StatelessWidget {
  final Contato item;
  final ContatosController controller;

  const _InterruptorDeIa({required this.item, required this.controller});

  @override
  Widget build(BuildContext context) {
    final ligada = item.iaAtiva;
    // A2 (plano 44) — na lista branca as mensagens nem entram: o interruptor
    // fica desabilitado, e o estado guardado volta quando ele sair da lista.
    final naLista = item.naListaBranca;
    final dica = naLista
        ? 'Na lista branca: o sistema ignora este número'
        : ligada
        ? 'IA ligada: responde a este contato'
        : 'IA desligada: este contato não recebe resposta automática';
    if (!sessaoPodeAlterar('/tenant/contatos')) {
      return Tooltip(
        message: dica,
        child: Icon(
          ligada ? Icons.smart_toy_outlined : Icons.smart_toy,
          key: ValueKey('ia-somente-leitura-${item.id}'),
          size: 20,
          color: ligada ? context.colors.accent : context.colors.fgMuted,
        ),
      );
    }
    return Tooltip(
      message: dica,
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Text(
            'IA',
            style: Theme.of(context).textTheme.bodySmall?.copyWith(
              color: ligada ? context.colors.fg : context.colors.fgMuted,
            ),
          ),
          Switch(
            key: ValueKey('ia-contato-${item.id}'),
            value: ligada,
            onChanged: naLista ? null : (v) => _alternar(context, v),
          ),
        ],
      ),
    );
  }

  Future<void> _alternar(BuildContext context, bool habilitado) async {
    final messenger = ScaffoldMessenger.of(context);
    final erro = await controller.definirIa(
      id: item.id,
      habilitado: habilitado,
    );
    if (erro == null) return;
    // Sem detalhe técnico; a linha já voltou ao estado anterior. A falta de
    // permissão tem texto próprio: a mensagem genérica da feature fala em
    // "ver os contatos", e quem está na tela os vê.
    final acao = habilitado ? 'ligar' : 'desligar';
    messenger.showSnackBar(
      SnackBar(
        content: Text(
          erro is ContatosAcessoNegado
              ? 'Você não tem permissão para $acao a IA dos contatos.'
              : 'Não foi possível $acao a IA: ${erro.message}',
        ),
      ),
    );
  }
}

/// Há quanto tempo foi a última mensagem. A data absoluta obrigaria a fazer a
/// conta de cabeça — o que interessa aqui é se foi hoje ou há meses.
String _quando(DateTime quando) {
  final dias = DateTime.now().difference(quando).inDays;
  if (dias <= 0) return 'hoje';
  if (dias == 1) return 'ontem';
  if (dias < 30) return 'há $dias dias';
  if (dias < 365) return 'há ${dias ~/ 30} meses';
  return 'há ${dias ~/ 365} anos';
}

class _Etiqueta extends StatelessWidget {
  final String texto;
  final Color cor;

  const _Etiqueta({super.key, required this.texto, required this.cor});

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
      decoration: BoxDecoration(
        color: cor.withValues(alpha: 0.12),
        borderRadius: BorderRadius.circular(4),
        border: Border.all(color: cor.withValues(alpha: 0.5)),
      ),
      child: Text(
        texto,
        style: TextStyle(fontSize: 10, fontWeight: FontWeight.bold, color: cor),
      ),
    );
  }
}
