import 'package:dependencies_module/dependencies_module.dart';

import '../../domain/errors/contatos_errors.dart';
import '../../domain/model/contato.dart';
import '../../domain/parameters/contatos_parameters.dart';
import '../../domain/services/cadastro_de_contato.dart';
import '../../../../shared/vincular_contato_a_cliente.dart';
import '../controllers/contatos_controllers.dart';
import 'dialogo_juntar.dart';

/// Cadastra um contato antes de qualquer mensagem (C4). `true` = cadastrou.
Future<bool> abrirCadastroDeContato(
  BuildContext context,
  CadastroDeContato cadastro,
) => _abrir(context, cadastro, null, somenteLeitura: false);

/// Abre o cadastro de um contato existente. `true` = algo foi gravado.
///
/// [somenteLeitura] para quem não tem `clientes:write`: vê tudo, não muda nada.
Future<bool> abrirEdicaoDeContato(
  BuildContext context,
  Contato contato,
  CadastroDeContato cadastro, {
  bool somenteLeitura = false,
}) => _abrir(context, cadastro, contato, somenteLeitura: somenteLeitura);

Future<bool> _abrir(
  BuildContext context,
  CadastroDeContato cadastro,
  Contato? existente, {
  required bool somenteLeitura,
}) async {
  // E-mails, números e empresas são gravados na hora, um a um: mesmo cancelando a janela, quem
  // chamou precisa saber que o cadastro mudou.
  var mudou = false;
  await showDialog<void>(
    context: context,
    builder: (_) => DialogoContato(
      cadastro: cadastro,
      existente: existente,
      somenteLeitura: somenteLeitura,
      aoMudar: () => mudou = true,
    ),
  );
  return mudou;
}

/// Os rótulos dos e-mails, na ordem do seletor.
const _rotulosDeEmail = {
  'trabalho': 'Trabalho',
  'pessoal': 'Pessoal',
  'outro': 'Outro',
};

const _rotulosDeNumero = {
  'celular': 'Celular',
  'trabalho': 'Trabalho',
  'casa': 'Casa',
  'outro': 'Outro',
};

/// Novo e editar contato (plano 47, F1), em seções.
class DialogoContato extends StatefulWidget {
  final CadastroDeContato cadastro;

  /// `null` = cadastro novo.
  final Contato? existente;
  final bool somenteLeitura;
  final VoidCallback aoMudar;

  const DialogoContato({
    super.key,
    required this.cadastro,
    required this.existente,
    required this.somenteLeitura,
    required this.aoMudar,
  });

  @override
  State<DialogoContato> createState() => _DialogoContatoState();
}

class _DialogoContatoState extends State<DialogoContato> {
  late final Contato? _existente = widget.existente;
  late final _nome = TextEditingController(text: _existente?.nomeContato);
  late final _telefone = TextEditingController(text: _existente?.telefone);
  late final _email = TextEditingController();
  late final _cargo = TextEditingController(text: _existente?.cargo);
  late final _setor = TextEditingController(text: _existente?.setor);
  late final _segmento = TextEditingController(text: _existente?.segmento);
  late final _observacoes = TextEditingController(
    text: _existente?.observacoes,
  );
  late List<EmailDeContato> _emails = _existente?.emails ?? const [];
  late List<NumeroDeContato> _numerosDoContato =
      _existente?.numeros ?? const [];
  late List<EmpresaDeContato> _empresas = _existente?.empresas ?? const [];

  bool _salvando = false;
  String? _erro;

  /// F5 — o dono do número recusado: o contato a juntar com este.
  int? _outroContato;

  bool get _editando => _existente != null;
  bool get _le => widget.somenteLeitura;

  @override
  void dispose() {
    for (final c in [
      _nome,
      _telefone,
      _email,
      _cargo,
      _setor,
      _segmento,
      _observacoes,
    ]) {
      c.dispose();
    }
    super.dispose();
  }

  Future<void> _salvar() async {
    final numero = _telefone.text.trim();
    // Só a conferência que não depende do servidor: ele é quem normaliza e sabe
    // o que aceita, e duplicar a regra aqui criaria duas verdades sobre o mesmo
    // formato.
    if (numero.isEmpty && !(_editando && _existente!.telefone.isEmpty)) {
      setState(() => _erro = 'Informe o telefone com DDD.');
      return;
    }
    setState(() {
      _salvando = true;
      _erro = null;
      _outroContato = null;
    });
    final falha = _editando
        ? await _gravarEdicao(numero)
        : await _criar(numero);
    if (!mounted) return;
    if (falha != null) {
      // O erro fica DENTRO da janela: fechá-la faria a pessoa perder o que
      // digitou.
      setState(() {
        _salvando = false;
        _erro = falha.message;
      });
      return;
    }
    Navigator.of(context).pop();
  }

  Future<ContatosError?> _criar(String numero) async {
    final res = await widget.cadastro.criar(
      CriarContatoParameters(
        telefone: numero,
        nomeContato: _nome.text.trim(),
        email: _email.text.trim(),
        cargo: _cargo.text.trim(),
        setor: _setor.text.trim(),
        segmento: _segmento.text.trim(),
        observacoes: _observacoes.text.trim(),
      ),
    );
    if (res case Failure(:final error)) return error;
    widget.aoMudar();
    return null;
  }

  /// Só o que mudou viaja: um campo que outra pessoa corrigiu enquanto esta
  /// janela estava aberta não volta ao valor antigo.
  Future<ContatosError?> _gravarEdicao(String numero) async {
    final antes = _existente!;
    String? novo(TextEditingController campo, String anterior) {
      final texto = campo.text.trim();
      return texto == anterior.trim() ? null : texto;
    }

    final p = AtualizarContatoParameters(
      id: antes.id,
      nomeContato: novo(_nome, antes.nomeContato),
      cargo: novo(_cargo, antes.cargo),
      setor: novo(_setor, antes.setor),
      segmento: novo(_segmento, antes.segmento),
      observacoes: novo(_observacoes, antes.observacoes),
      // Reenviar o mesmo número faria a recusa por histórico aparecer em toda
      // edição de nome.
      telefone: numero == antes.telefone ? '' : numero,
    );
    if (p.vazio) return null;
    final res = await widget.cadastro.atualizar(p);
    if (res case Failure(:final error)) return error;
    widget.aoMudar();
    return null;
  }

  Future<void> _mudarEmails(
    Future<ReturnSuccessOrError<List<EmailDeContato>, ContatosError>> Function()
    acao,
  ) => _gravarNaHora(acao, (lista) => _emails = lista);

  /// F2 (plano 47) — liga, desliga ou torna principal.
  Future<void> _mudarEmpresa(int clienteId, AcaoNaEmpresa acao) =>
      _gravarNaHora(
        () => widget.cadastro.alterarEmpresa(
          AlterarEmpresaParameters(
            contatoId: _existente!.id,
            clienteId: clienteId,
            acao: acao,
          ),
        ),
        (lista) => _empresas = lista,
      );

  Future<void> _vincularEmpresa() async {
    final clienteId = await escolherCliente(context);
    if (clienteId == null || !mounted) return;
    await _mudarEmpresa(clienteId, AcaoNaEmpresa.ligar);
  }

  /// Grava uma mudança e troca a lista da tela pela que o servidor devolve.
  Future<void> _gravarNaHora<T>(
    Future<ReturnSuccessOrError<List<T>, ContatosError>> Function() acao,
    void Function(List<T> lista) receber,
  ) async {
    setState(() {
      _salvando = true;
      _erro = null;
      _outroContato = null;
    });
    final res = await acao();
    if (res case Success()) widget.aoMudar();
    if (!mounted) return;
    setState(() {
      _salvando = false;
      switch (res) {
        case Success(:final value):
          receber(value);
        case Failure(:final error):
          _erro = error.message;
          if (error case NumeroDeOutroContato(:final contatoId)) {
            _outroContato = contatoId;
          }
      }
    });
  }

  /// F5 (plano 47) — o número é de outro contato da mesma pessoa. Depois de
  /// juntar, o cadastro aberto está velho: a janela fecha.
  Future<void> _juntarCom(int outro) async {
    final juncao = juncaoDaSessao();
    if (juncao == null) return;
    final juntou = await abrirJuncao(
      context,
      juncao,
      contatoA: _existente!.id,
      contatoB: outro,
    );
    if (!juntou) return;
    widget.aoMudar();
    if (mounted) Navigator.of(context).pop();
  }

  Future<void> _editarEmail(EmailDeContato? atual) async {
    final pedido = await showDialog<({String email, String rotulo})>(
      context: context,
      builder: (_) => _DialogoDeEmail(atual: atual),
    );
    if (pedido == null || !mounted) return;
    await _mudarEmails(
      () => widget.cadastro.salvarEmail(
        SalvarEmailParameters(
          contatoId: _existente!.id,
          emailId: atual?.id ?? 0,
          email: pedido.email,
          rotulo: pedido.rotulo,
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final existente = _existente;
    return AlertDialog(
      title: Text(
        !_editando
            ? 'Novo contato'
            : _le
            ? 'Contato'
            : 'Editar contato',
      ),
      content: SizedBox(
        width: 460,
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (_erro != null) ...[
                Container(
                  key: const ValueKey('erro-do-contato'),
                  padding: const EdgeInsets.all(AppSpacing.sm),
                  decoration: BoxDecoration(
                    color: context.colors.dangerSoft,
                    borderRadius: AppRadius.md,
                  ),
                  child: Text(
                    _erro!,
                    style: TextStyle(
                      color: context.colors.danger,
                      fontSize: 13,
                    ),
                  ),
                ),
                if (_outroContato case final outro?
                    when juncaoDaSessao() != null)
                  Align(
                    alignment: Alignment.centerLeft,
                    child: TextButton.icon(
                      key: const ValueKey('juntar-com-o-dono'),
                      icon: const Icon(Icons.merge),
                      label: const Text('É a mesma pessoa: juntar'),
                      onPressed: _salvando ? null : () => _juntarCom(outro),
                    ),
                  ),
                const SizedBox(height: AppSpacing.md),
              ],
              _SecaoDoCadastro(
                titulo: 'Identificação',
                filhos: [
                  _campo('nome', 'Nome', _nome),
                  if (existente != null &&
                      existente.nomePerfilWhatsapp.isNotEmpty)
                    _nota(
                      'No WhatsApp esta pessoa se identifica como '
                      '"${existente.nomePerfilWhatsapp}".',
                    ),
                ],
              ),
              _SecaoDoCadastro(
                titulo: 'Trabalho',
                filhos: [
                  _campo('cargo', 'Cargo', _cargo),
                  _campo('setor', 'Setor', _setor),
                  _campo('segmento', 'Segmento', _segmento),
                ],
              ),
              if (_editando)
                _SecaoDoCadastro(
                  titulo: 'Empresas',
                  filhos: _secaoDeEmpresas(),
                ),
              _SecaoDoCadastro(titulo: 'Números', filhos: _secaoDeNumeros()),
              _SecaoDoCadastro(titulo: 'E-mails', filhos: _secaoDeEmails()),
              _SecaoDoCadastro(
                titulo: 'Observações',
                filhos: [
                  _campo('observacoes', 'Observações', _observacoes, linhas: 4),
                  if (!_le)
                    _nota(
                      'Não registre saúde, religião, opinião política ou outro '
                      'dado sensível.',
                    ),
                ],
              ),
            ],
          ),
        ),
      ),
      actions: [
        TextButton(
          onPressed: _salvando ? null : () => Navigator.of(context).pop(),
          child: Text(_le ? 'Fechar' : 'Cancelar'),
        ),
        if (!_le)
          PrimaryButton(
            label: _editando ? 'Salvar' : 'Cadastrar',
            expand: false,
            isLoading: _salvando,
            onPressed: _salvando ? null : _salvar,
          ),
      ],
    );
  }

  /// F4 (plano 47) — o servidor guarda a lista de números: ela é a edição, e o
  /// campo solto só fica no cadastro novo e em servidor anterior.
  bool get _temListaDeNumeros => _numerosDoContato.any((n) => n.id > 0);

  List<Widget> _secaoDeNumeros() => _temListaDeNumeros
      ? [
          for (final n in _numerosDoContato) _linhaDoNumero(n),
          if (!_le)
            Align(
              alignment: Alignment.centerLeft,
              child: TextButton.icon(
                key: const ValueKey('adicionar-numero'),
                icon: const Icon(Icons.add, size: 16),
                label: const Text('Adicionar número'),
                onPressed: _salvando ? null : _adicionarNumero,
              ),
            ),
        ]
      : [
          _campo(
            'telefone',
            _editando ? 'Número principal' : 'Telefone com DDD',
            _telefone,
            dica: 'ex: 11 99999-8888',
            teclado: TextInputType.phone,
          ),
          if (!_le)
            _nota(
              _editando
                  ? 'O número só pode mudar enquanto este contato não tiver '
                        'conversa: o histórico está amarrado a ele.'
                  : 'É por este número que o WhatsApp reconhece o cliente. Sem '
                        'o código do país, assumimos o Brasil (55).',
            ),
        ];

  Widget _linhaDoNumero(NumeroDeContato n) => ListTile(
    key: ValueKey('numero-${n.id}'),
    dense: true,
    contentPadding: EdgeInsets.zero,
    title: Text(n.reconhecido ? n.telefone : 'Número não reconhecido'),
    subtitle: Text(
      [
        if (n.reconhecido) _rotulosDeNumero[n.rotulo] ?? n.rotulo,
        if (!n.reconhecido) 'O WhatsApp não informou o telefone',
        if (n.principal) 'principal',
        if (n.naListaBranca) 'ignorado',
      ].join(' · '),
    ),
    trailing: _le
        ? null
        : n.reconhecido
        ? _menuDoNumero(n)
        : TextButton(
            onPressed: _salvando
                ? null
                : () => _adicionarNumero(principal: true),
            child: const Text('Informar o número'),
          ),
  );

  Widget _menuDoNumero(NumeroDeContato n) => PopupMenuButton<VoidCallback>(
    key: ValueKey('menu-numero-${n.id}'),
    enabled: !_salvando,
    tooltip: 'Opções do número',
    onSelected: (acao) => acao(),
    itemBuilder: (_) => [
      if (!n.principal)
        PopupMenuItem(
          value: () =>
              _mudarNumero(AcaoNoNumero.alterar, id: n.id, principal: true),
          child: const Text('Tornar principal'),
        ),
      for (final r in _rotulosDeNumero.entries)
        if (r.key != n.rotulo)
          PopupMenuItem(
            value: () =>
                _mudarNumero(AcaoNoNumero.alterar, id: n.id, rotulo: r.key),
            child: Text('Marcar como ${r.value.toLowerCase()}'),
          ),
      PopupMenuItem(
        value: () => _mudarNumero(AcaoNoNumero.remover, id: n.id),
        child: const Text('Remover'),
      ),
    ],
  );

  Future<void> _mudarNumero(
    AcaoNoNumero acao, {
    int id = 0,
    String telefone = '',
    String? rotulo,
    bool principal = false,
  }) => _gravarNaHora(
    () => widget.cadastro.alterarNumero(
      AlterarNumeroParameters(
        contatoId: _existente!.id,
        acao: acao,
        numeroId: id,
        telefone: telefone,
        rotulo: rotulo,
        principal: principal,
      ),
    ),
    (lista) => _numerosDoContato = lista,
  );

  Future<void> _adicionarNumero({bool principal = false}) async {
    final pedido = await showDialog<({String telefone, String rotulo})>(
      context: context,
      builder: (_) => const _DialogoDeNumero(),
    );
    if (pedido == null || !mounted) return;
    await _mudarNumero(
      AcaoNoNumero.adicionar,
      telefone: pedido.telefone,
      rotulo: pedido.rotulo,
      principal: principal,
    );
  }

  List<Widget> _secaoDeEmpresas() => [
    if (_empresas.isEmpty) _nota('Nenhuma empresa ligada.'),
    for (final e in _empresas)
      ListTile(
        key: ValueKey('empresa-${e.clienteId}'),
        dense: true,
        contentPadding: EdgeInsets.zero,
        leading: const Icon(Icons.business_outlined, size: 18),
        title: Text(e.exibicao),
        subtitle: e.principal ? const Text('principal') : null,
        trailing: _le ? null : _menuDaEmpresa(e),
      ),
    if (!_le)
      Align(
        alignment: Alignment.centerLeft,
        child: TextButton.icon(
          key: const ValueKey('vincular-empresa'),
          icon: const Icon(Icons.link, size: 16),
          label: const Text('Vincular a cliente'),
          onPressed: _salvando ? null : _vincularEmpresa,
        ),
      ),
  ];

  Widget _menuDaEmpresa(EmpresaDeContato e) => PopupMenuButton<AcaoNaEmpresa>(
    key: ValueKey('menu-empresa-${e.clienteId}'),
    enabled: !_salvando,
    tooltip: 'Opções da empresa',
    onSelected: (acao) => _mudarEmpresa(e.clienteId, acao),
    itemBuilder: (_) => [
      if (!e.principal)
        const PopupMenuItem(
          value: AcaoNaEmpresa.tornarPrincipal,
          child: Text('Tornar principal'),
        ),
      const PopupMenuItem(
        value: AcaoNaEmpresa.desligar,
        child: Text('Desvincular'),
      ),
    ],
  );

  List<Widget> _secaoDeEmails() {
    if (!_editando) {
      return [
        _campo(
          'email',
          'E-mail (opcional)',
          _email,
          teclado: TextInputType.emailAddress,
        ),
      ];
    }
    return [
      if (_emails.isEmpty) _nota('Nenhum e-mail cadastrado.'),
      for (final e in _emails)
        ListTile(
          key: ValueKey('email-${e.id}'),
          dense: true,
          contentPadding: EdgeInsets.zero,
          title: Text(e.email),
          subtitle: Text(
            [
              _rotulosDeEmail[e.rotulo] ?? e.rotulo,
              if (e.principal) 'principal',
              if (e.pelaIa) 'pela conversa',
            ].join(' · '),
          ),
          trailing: _le || e.id == 0 ? null : _menuDoEmail(e),
        ),
      if (!_le)
        Align(
          alignment: Alignment.centerLeft,
          child: TextButton.icon(
            key: const ValueKey('adicionar-email'),
            icon: const Icon(Icons.add, size: 16),
            label: const Text('Adicionar e-mail'),
            onPressed: _salvando ? null : () => _editarEmail(null),
          ),
        ),
    ];
  }

  Widget _menuDoEmail(EmailDeContato e) => PopupMenuButton<VoidCallback>(
    key: ValueKey('menu-email-${e.id}'),
    enabled: !_salvando,
    tooltip: 'Opções do e-mail',
    onSelected: (acao) => acao(),
    itemBuilder: (_) => [
      if (!e.principal)
        PopupMenuItem(
          value: () => _mudarEmails(
            () => widget.cadastro.salvarEmail(
              SalvarEmailParameters(
                contatoId: _existente!.id,
                emailId: e.id,
                principal: true,
              ),
            ),
          ),
          child: const Text('Tornar principal'),
        ),
      PopupMenuItem(value: () => _editarEmail(e), child: const Text('Editar')),
      PopupMenuItem(
        value: () => _mudarEmails(
          () => widget.cadastro.removerEmail(
            RemoverEmailParameters(contatoId: _existente!.id, emailId: e.id),
          ),
        ),
        child: const Text('Remover'),
      ),
    ],
  );

  Widget _campo(
    String chave,
    String rotulo,
    TextEditingController controle, {
    String? dica,
    int linhas = 1,
    TextInputType? teclado,
  }) => Padding(
    padding: const EdgeInsets.only(bottom: AppSpacing.sm),
    child: TextField(
      key: ValueKey('campo-$chave'),
      controller: controle,
      readOnly: _le,
      minLines: 1,
      maxLines: linhas,
      keyboardType: teclado,
      decoration: InputDecoration(
        labelText: rotulo,
        hintText: dica,
        isDense: true,
      ),
    ),
  );

  Widget _nota(String texto) => Padding(
    padding: const EdgeInsets.only(bottom: AppSpacing.sm),
    child: Text(
      texto,
      style: Theme.of(context).textTheme.bodySmall
          ?.copyWith(color: context.colors.fgMuted),
    ),
  );
}

class _SecaoDoCadastro extends StatelessWidget {
  final String titulo;
  final List<Widget> filhos;

  const _SecaoDoCadastro({required this.titulo, required this.filhos});

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.only(bottom: AppSpacing.md),
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(titulo, style: Theme.of(context).textTheme.titleSmall),
        const SizedBox(height: AppSpacing.xs),
        ...filhos,
      ],
    ),
  );
}

/// Endereço e rótulo de um e-mail.
class _DialogoDeEmail extends StatefulWidget {
  final EmailDeContato? atual;

  const _DialogoDeEmail({required this.atual});

  @override
  State<_DialogoDeEmail> createState() => _DialogoDeEmailState();
}

class _DialogoDeEmailState extends State<_DialogoDeEmail> {
  late final _email = TextEditingController(text: widget.atual?.email);
  late String _rotulo = widget.atual?.rotulo ?? 'trabalho';

  @override
  void dispose() {
    _email.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => AlertDialog(
    title: Text(widget.atual == null ? 'Adicionar e-mail' : 'Editar e-mail'),
    content: SizedBox(
      width: 360,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          TextField(
            key: const ValueKey('campo-endereco-de-email'),
            controller: _email,
            autofocus: true,
            keyboardType: TextInputType.emailAddress,
            decoration: const InputDecoration(labelText: 'E-mail'),
          ),
          const SizedBox(height: AppSpacing.sm),
          DropdownButtonFormField<String>(
            initialValue: _rotulo,
            decoration: const InputDecoration(labelText: 'Tipo'),
            items: [
              for (final r in _rotulosDeEmail.entries)
                DropdownMenuItem(value: r.key, child: Text(r.value)),
            ],
            onChanged: (v) => _rotulo = v ?? _rotulo,
          ),
        ],
      ),
    ),
    actions: [
      TextButton(
        onPressed: () => Navigator.of(context).pop(),
        child: const Text('Cancelar'),
      ),
      FilledButton(
        key: const ValueKey('confirmar-email'),
        onPressed: () =>
            Navigator.of(context)
                .pop((email: _email.text.trim(), rotulo: _rotulo)),
        child: const Text('Salvar e-mail'),
      ),
    ],
  );
}

/// Número e rótulo de um telefone novo do contato (plano 47, F4).
class _DialogoDeNumero extends StatefulWidget {
  const _DialogoDeNumero();

  @override
  State<_DialogoDeNumero> createState() => _DialogoDeNumeroState();
}

class _DialogoDeNumeroState extends State<_DialogoDeNumero> {
  final _telefone = TextEditingController();
  String _rotulo = 'celular';

  @override
  void dispose() {
    _telefone.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => AlertDialog(
    title: const Text('Adicionar número'),
    content: SizedBox(
      width: 360,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          TextField(
            key: const ValueKey('campo-novo-numero'),
            controller: _telefone,
            autofocus: true,
            keyboardType: TextInputType.phone,
            decoration: const InputDecoration(
              labelText: 'Telefone com DDD',
              hintText: 'ex: 11 99999-8888',
            ),
          ),
          const SizedBox(height: AppSpacing.sm),
          DropdownButtonFormField<String>(
            initialValue: _rotulo,
            decoration: const InputDecoration(labelText: 'Tipo'),
            items: [
              for (final r in _rotulosDeNumero.entries)
                DropdownMenuItem(value: r.key, child: Text(r.value)),
            ],
            onChanged: (v) => _rotulo = v ?? _rotulo,
          ),
        ],
      ),
    ),
    actions: [
      TextButton(
        onPressed: () => Navigator.of(context).pop(),
        child: const Text('Cancelar'),
      ),
      FilledButton(
        key: const ValueKey('confirmar-numero'),
        onPressed: () {
          final telefone = _telefone.text.trim();
          if (telefone.isEmpty) return;
          Navigator.of(context).pop((telefone: telefone, rotulo: _rotulo));
        },
        child: const Text('Salvar número'),
      ),
    ],
  );
}

/// Tirar da lista pede confirmação e diz o que acontece com o histórico.
Future<void> abrirDesativacaoDeContato(
  BuildContext context,
  Contato contato,
  ContatosController controller,
) async {
  final messenger = ScaffoldMessenger.of(context);
  final confirmou = await showDialog<bool>(
    context: context,
    builder: (ctx) => AlertDialog(
      title: const Text('Tirar da lista?'),
      content: Text(
        '"${contato.exibicao}" some da lista de contatos. As conversas dele '
        'continuam guardadas, e se ele mandar mensagem de novo o contato '
        'volta a aparecer.',
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(ctx).pop(false),
          child: const Text('Cancelar'),
        ),
        TextButton(
          onPressed: () => Navigator.of(ctx).pop(true),
          child: const Text('Tirar da lista'),
        ),
      ],
    ),
  );

  if (confirmou != true) return;

  final falha = await controller.definirAtivo(id: contato.id, ativo: false);
  if (falha != null) {
    messenger.showSnackBar(SnackBar(content: Text(falha.message)));
  }
}
